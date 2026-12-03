use base64::{engine::general_purpose::STANDARD, Engine};
use borsh::BorshDeserialize;
use fs2::FileExt;
use perp_local_margin::{Market, Trader, MARKET_TAG, TRADER_TAG};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    error::Error,
    fs::{self, File, OpenOptions},
    io::Write,
    path::Path,
    thread,
    time::Duration,
};
type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn rpc(url: &str, method: &str, params: Value) -> Result<Value> {
    let reply = minreq::post(url)
        .with_timeout(6)
        .with_json(&json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}))?
        .send()?;
    let msg = reply.json::<Value>()?;
    if let Some(err) = msg.get("error") {
        return Err(format!("{method}: {err}").into());
    }
    msg.get("result")
        .cloned()
        .ok_or_else(|| "missing RPC result".into())
}
fn bytes(account: &Value, owner: &str) -> Result<Vec<u8>> {
    if account["owner"] != owner || account["executable"] != false || account["data"][1] != "base64"
    {
        return Err("missing or invalid protocol account".into());
    }
    Ok(STANDARD.decode(account["data"][0].as_str().ok_or("bad encoding")?)?)
}
fn pkey(b: &[u8]) -> String {
    bs58::encode(b).into_string()
}

fn observe(url: &str, program: &str, keys: &[String], minimum: u64) -> Result<Value> {
    let options = json!({"commitment":"finalized","minContextSlot":minimum,"encoding":"base64"});
    let reply = rpc(url, "getMultipleAccounts", json!([keys, options]))?;
    let slot = reply["context"]["slot"]
        .as_u64()
        .ok_or("missing context slot")?;
    let accounts = reply["value"].as_array().ok_or("missing accounts")?;
    if accounts.len() != keys.len() || slot < minimum {
        return Err("incoherent finalized snapshot".into());
    }
    let m = Market::try_from_slice(&bytes(&accounts[0], program)?)?;
    if m.tag != MARKET_TAG {
        return Err("market discriminator".into());
    }
    let mut traders = serde_json::Map::new();
    for (key, raw) in keys[1..].iter().zip(&accounts[1..]) {
        let t = Trader::try_from_slice(&bytes(raw, program)?)?;
        if t.tag != TRADER_TAG || pkey(&t.market) != keys[0] {
            return Err("trader association".into());
        }
        let h = t.health(&m).map_err(|e| format!("health: {e:?}"))?;
        traders.insert(key.clone(), json!({
            "owner":pkey(&t.owner), "revision":t.revision,"qty":t.qty,"basis":t.basis,"cash":t.cash,
            "funding_index":t.funding_index,"pending_funding":h.pending_funding,"unrealized":h.unrealized,
            "equity":h.equity,"initial":h.initial,"maintenance":h.maintenance,
            "liquidation_eligible": m.fresh(slot).is_ok() && h.liquidation_eligible(),
        }));
    }
    Ok(
        json!({"slot":slot, "market":{"revision":m.revision,"mark":m.mark,"observed_slot":m.observed_slot,
        "fresh":m.fresh(slot).is_ok(),"max_age":m.max_age,"funding_slot":m.funding_slot,
        "funding_index":m.funding_index,"fees":m.fees,"last_fill":m.last_fill,
        "initial_bps":m.initial_bps,"maintenance_bps":m.maintenance_bps,"fee_bps":m.fee_bps,
        "authority":pkey(&m.authority),"mint":pkey(&m.mint),"vault":pkey(&m.vault)}, "traders":traders}),
    )
}

fn reconcile(url: &str, path: &Path, program: &str, keys: &[String]) -> Result<()> {
    let mut lock_path = path.as_os_str().to_owned();
    lock_path.push(".lock");
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock_path)?;
    file.try_lock_exclusive()?;
    let genesis = rpc(url, "getGenesisHash", json!([]))?;
    let binding = json!({"schema":1,"genesis":genesis,"program":program,"accounts":keys});
    let old: Option<Value> = match fs::read(path) {
        Ok(bytes) => Some(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let mut min_slot = 0;
    if let Some(previous) = &old {
        // Older checkpoints kept the caller's trader order. Market identity
        // is positional, but changing the order of the trader set is harmless.
        let mut previous_binding = previous["binding"].clone();
        let accounts = previous_binding
            .get_mut("accounts")
            .and_then(Value::as_array_mut)
            .ok_or("bad checkpoint account list")?;
        if accounts.is_empty() || accounts.iter().any(|key| !key.is_string()) {
            return Err("bad checkpoint account list".into());
        }
        accounts[1..].sort_unstable_by(|a, b| a.as_str().cmp(&b.as_str()));
        if previous_binding != binding {
            return Err("checkpoint belongs to a different cluster or account set".into());
        }
        min_slot = previous["state"]["slot"]
            .as_u64()
            .ok_or("bad checkpoint slot")?;
    }
    let state = observe(url, program, keys, min_slot)?;
    if rpc(url, "getGenesisHash", json!([]))? != genesis {
        return Err("local cluster changed while observing accounts".into());
    }
    let mut differences = vec![];
    if let Some(previous) = &old {
        let before = &previous["state"];
        if before["market"] != state["market"] {
            differences.push(json!({"account":keys[0],"indexed":before["market"],"authoritative":state["market"]}));
        }
        for key in &keys[1..] {
            if before["traders"][key] != state["traders"][key] {
                differences.push(json!({"account":key,"indexed":before["traders"][key],"authoritative":state["traders"][key]}));
            }
        }
    }
    let checkpoint = json!({"binding":binding,"state":state,"reconciliation":{"from_slot":min_slot,
        "to_slot":state["slot"],"changes":differences,"initialized":old.is_none()}});
    let directory = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut dst = tempfile::NamedTempFile::new_in(directory)?;
    writeln!(dst, "{}", serde_json::to_string_pretty(&checkpoint)?)?;
    dst.as_file().sync_all()?;
    dst.persist(path)?;
    File::open(directory)?.sync_all()?;
    println!("{}", checkpoint["reconciliation"]);
    Ok(())
}
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() < 6 || !matches!(args[0].as_str(), "once" | "watch") {
        return Err("usage: perp-local-index <once|watch> <http://127.0.0.1:PORT> <checkpoint.json> PROGRAM MARKET TRADER...".into());
    }
    let port: u16 = args[1]
        .strip_prefix("http://127.0.0.1:")
        .ok_or("use local RPC")?
        .parse()?;
    if port == 0 {
        return Err("invalid port".into());
    }
    let mut keys = args[4..].to_vec();
    if keys.len() > 100 || keys.iter().collect::<BTreeSet<_>>().len() != keys.len() {
        return Err("invalid account set".into());
    }
    keys[1..].sort_unstable();
    loop {
        let result = reconcile(&args[1], Path::new(&args[2]), &args[3], &keys);
        if args[0] == "once" {
            return result;
        }
        if let Err(e) = result {
            eprintln!("{}", json!({"status":"retry","error":e.to_string()}));
        }
        thread::sleep(Duration::from_secs(2));
    }
}
