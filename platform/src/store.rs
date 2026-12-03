use crate::{monitor::Monitor, AdmissionRules, Receipt, Request, Venue};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::{error::Error, path::Path, time::Duration};

pub type StoreResult<T> = Result<T, Box<dyn Error>>;

#[derive(Default)]
struct Projection {
    venue: Venue,
    monitor: Monitor,
    sequence: i64,
}

impl Projection {
    fn apply(&mut self, request: &Request, rules: AdmissionRules) -> Receipt {
        let start = self.venue.financial.events().len();
        let receipt = self.venue.execute_once(request, rules);
        self.monitor
            .advance(&self.venue.financial, start, self.venue.now);
        receipt
    }

    fn catch_up(&mut self, db: &Connection) -> StoreResult<()> {
        let sql = match Store::schema_version(db)? {
            1 => "SELECT seq,request,receipt,id,events,1 FROM requests WHERE seq>? ORDER BY seq",
            _ => {
                "SELECT seq,request,receipt,id,events,rules FROM requests WHERE seq>? ORDER BY seq"
            }
        };
        let mut stmt = db.prepare(sql)?;
        let mut rows = stmt.query([self.sequence])?;
        while let Some(row) = rows.next()? {
            let sequence: i64 = row.get(0)?;
            if sequence != self.sequence + 1 {
                return Err("journal gap".into());
            }
            let request: Request = serde_json::from_str(&row.get::<_, String>(1)?)?;
            let expected: Receipt = serde_json::from_str(&row.get::<_, String>(2)?)?;
            let start = self.venue.core().events().len();
            let events: Vec<perp_risk_core::Event> =
                serde_json::from_str(&row.get::<_, String>(4)?)?;
            let rules = match row.get::<_, i64>(5)? {
                1 => AdmissionRules::V1,
                2 => AdmissionRules::V2,
                version => {
                    return Err(format!("unknown rules {version} at journal row {sequence}").into())
                }
            };
            if request.id.to_string() != row.get::<_, String>(3)?
                || self.apply(&request, rules) != expected
                || self.venue.core().events()[start..] != events
            {
                return Err(format!("receipt divergence at journal row {sequence}").into());
            }
            self.sequence = sequence;
        }
        Ok(())
    }

    fn refresh(&mut self, db: &Connection) -> StoreResult<()> {
        // Schema and rows must refer to the same SQLite snapshot during migration.
        let tx = db.unchecked_transaction()?;
        self.catch_up(&tx)?;
        tx.commit()?;
        Ok(())
    }
}

pub struct Store {
    db: Connection,
    state: Projection,
}

impl Store {
    pub fn open(path: &Path) -> StoreResult<Self> {
        let mut db = Connection::open(path)?;
        db.busy_timeout(Duration::from_secs(15))?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let empty: bool =
            tx.query_row("SELECT NOT EXISTS(SELECT 1 FROM sqlite_schema)", [], |r| {
                r.get(0)
            })?;
        if empty {
            tx.execute_batch(
                "CREATE TABLE requests (
                seq INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE, request TEXT NOT NULL,
                receipt TEXT NOT NULL, events TEXT NOT NULL, rules INTEGER NOT NULL CHECK(rules IN (1,2))
            );
            PRAGMA application_id=0x50525031;
            PRAGMA user_version=2;",
            )?;
        }
        let mut state = Projection::default();
        if Self::schema_version(&tx)? == 1 {
            // Verify every old receipt under its original financial rules before
            // changing the schema. Existing request, receipt and event bytes stay intact.
            state.catch_up(&tx)?;
            tx.execute_batch("ALTER TABLE requests ADD COLUMN rules INTEGER NOT NULL DEFAULT 1 CHECK(rules IN (1,2));
                              PRAGMA user_version=2;")?;
        }
        tx.commit()?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;")?;
        Self::load(db, state)
    }

    fn schema_version(db: &Connection) -> StoreResult<i64> {
        let id: i64 = db.query_row("PRAGMA application_id", [], |r| r.get(0))?;
        let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if id != 0x50525031 || !matches!(version, 1 | 2) {
            return Err("unrecognized journal or financial protocol version".into());
        }
        Ok(version)
    }

    pub fn read(path: &Path) -> StoreResult<Self> {
        let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.busy_timeout(Duration::from_secs(15))?;
        Self::load(db, Projection::default())
    }

    fn load(db: Connection, mut state: Projection) -> StoreResult<Self> {
        state.refresh(&db)?;
        Ok(Self { db, state })
    }

    pub fn venue(&self) -> &Venue {
        &self.state.venue
    }
    pub fn monitor(&self) -> &Monitor {
        &self.state.monitor
    }
    pub fn sequence(&self) -> i64 {
        self.state.sequence
    }

    /// Consume this read projection for an uncommitted what-if calculation.
    pub fn preview(mut self, request: &Request) -> StoreResult<serde_json::Value> {
        let sequence = self.sequence();
        if self
            .db
            .query_row(
                "SELECT 1 FROM requests WHERE id=? AND seq<=?",
                params![request.id.to_string(), sequence],
                |_| Ok(()),
            )
            .optional()?
            .is_some()
        {
            return Err("preview requires a new request id".into());
        }
        let before = serde_json::to_value(&self.state.monitor.health)?;
        let reservation = if let crate::Action::Limit(o) = request.action {
            Some(self.venue().core().projected_order(
                o.account,
                o.order,
                perp_risk_core::Order {
                    market: o.market,
                    qty: o.qty,
                    limit: o.limit,
                    reduce_only: o.reduce_only,
                },
                request.at,
            ))
        } else {
            None
        };
        let receipt = self.state.apply(request, AdmissionRules::V2);
        Ok(
            serde_json::json!({"journal_sequence":sequence,"evaluated_at":request.at,
            "receipt":receipt,"health_before":before,"health_after":self.state.monitor.health,
            "projected_resting_order_health":reservation,
            "market_context":self.state.venue.financial.markets()}),
        )
    }

    pub fn submit(&mut self, request: &Request) -> StoreResult<Receipt> {
        let result = self.transaction(request);
        if result.is_err() {
            // A commit error can be ambiguous. Discard the process-local projection.
            // The next writer reads the committed prefix before testing idempotency.
            self.state = Projection::default();
            self.state.refresh(&self.db)?;
        }
        result
    }
    fn transaction(&mut self, request: &Request) -> StoreResult<Receipt> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        self.state.catch_up(&tx)?;
        let key = request.id.to_string();
        let existing: Option<(String, String)> = tx
            .query_row(
                "SELECT request,receipt FROM requests WHERE id=?",
                [&key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((original, receipt)) = existing {
            if *request != serde_json::from_str::<Request>(&original)? {
                return Err(format!("conflicting payload for request {key}").into());
            }
            return Ok(serde_json::from_str(&receipt)?);
        }
        let start = self.state.venue.core().events().len();
        let receipt = self.state.apply(request, AdmissionRules::V2);
        tx.execute(
            "INSERT INTO requests(id,request,receipt,events,rules) VALUES(?,?,?,?,2)",
            params![
                key,
                serde_json::to_string(request)?,
                serde_json::to_string(&receipt)?,
                serde_json::to_string(&self.state.venue.core().events()[start..])?
            ],
        )?;
        let sequence = tx.last_insert_rowid();
        tx.commit()?;
        self.state.sequence = sequence;
        Ok(receipt)
    }
    /// SQLite captures one consistent journal prefix, including commits still in the WAL.
    pub fn snapshot(&self, destination: &Path) -> StoreResult<()> {
        if destination.exists() {
            return Err("snapshot destination already exists".into());
        }
        let parent = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let staging = tempfile::NamedTempFile::new_in(parent)?;
        self.db.execute(
            "VACUUM INTO ?1",
            [staging.path().to_str().ok_or("invalid snapshot path")?],
        )?;
        staging.as_file().sync_all()?;
        // Install the finished snapshot without replacing a concurrently created
        // path, including a symlink. An interrupted copy never becomes the destination.
        staging.persist_noclobber(destination)?;
        #[cfg(unix)]
        std::fs::File::open(parent)?.sync_all()?;
        Ok(())
    }
}
