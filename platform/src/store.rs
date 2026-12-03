use crate::{monitor::Monitor, Receipt, Request, Venue};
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
    fn apply(&mut self, request: &Request) -> Receipt {
        let start = self.venue.financial.events().len();
        let receipt = self.venue.execute(request);
        self.monitor
            .advance(&self.venue.financial, start, self.venue.now);
        receipt
    }

    fn catch_up(&mut self, db: &Connection) -> StoreResult<()> {
        let mut stmt = db.prepare(
            "SELECT seq,request,receipt,id,events FROM requests WHERE seq>? ORDER BY seq",
        )?;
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
            if request.id.to_string() != row.get::<_, String>(3)?
                || self.apply(&request) != expected
                || self.venue.core().events()[start..] != events
            {
                return Err(format!("receipt divergence at journal row {sequence}").into());
            }
            self.sequence = sequence;
        }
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
                receipt TEXT NOT NULL, events TEXT NOT NULL
            );
            PRAGMA application_id=0x50525031;
            PRAGMA user_version=1;",
            )?;
        }
        Self::check_schema(&tx)?;
        tx.commit()?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;")?;
        Self::load(db)
    }

    fn check_schema(db: &Connection) -> StoreResult<()> {
        let id: i64 = db.query_row("PRAGMA application_id", [], |r| r.get(0))?;
        let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if id != 0x50525031 || version != 1 {
            return Err("unrecognized journal or financial protocol version".into());
        }
        Ok(())
    }

    pub fn read(path: &Path) -> StoreResult<Self> {
        let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.busy_timeout(Duration::from_secs(15))?;
        Self::check_schema(&db)?;
        Self::load(db)
    }

    fn load(db: Connection) -> StoreResult<Self> {
        let mut store = Self {
            db,
            state: Projection::default(),
        };
        store.state.catch_up(&store.db)?;
        Ok(store)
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
                "SELECT 1 FROM requests WHERE id=?",
                [request.id.to_string()],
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
        let receipt = self.state.apply(request);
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
            self.state.catch_up(&self.db)?;
        }
        result
    }
    fn transaction(&mut self, request: &Request) -> StoreResult<Receipt> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        self.state.catch_up(&tx)?;
        let encoded = serde_json::to_string(request)?;
        let key = request.id.to_string();
        let existing: Option<(String, String)> = tx
            .query_row(
                "SELECT request,receipt FROM requests WHERE id=?",
                [&key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((original, receipt)) = existing {
            if encoded != original {
                return Err(format!("conflicting payload for request {key}").into());
            }
            return Ok(serde_json::from_str(&receipt)?);
        }
        let start = self.state.venue.core().events().len();
        let receipt = self.state.apply(request);
        tx.execute(
            "INSERT INTO requests(id,request,receipt,events) VALUES(?,?,?,?)",
            params![
                key,
                encoded,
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
        self.db.execute(
            "VACUUM INTO ?1",
            [destination.to_str().ok_or("invalid snapshot path")?],
        )?;
        Ok(())
    }
}
