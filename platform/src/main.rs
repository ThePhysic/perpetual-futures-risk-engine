use perp_platform::{
    store::{Store, StoreResult},
    Request,
};
use serde_json::json;
use std::{
    env,
    fs::File,
    io::{self, BufRead, BufReader},
    path::Path,
};

fn main() -> StoreResult<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [verb, path, rest @ ..] = args.as_slice() else {
        return Err("usage: perp-platform {run|preview|inspect|ledger|snapshot|verify} DATABASE [INPUT or DESTINATION]".into());
    };
    let mut store = if verb == "run" {
        Store::open(Path::new(path))?
    } else {
        Store::read(Path::new(path))?
    };
    match (verb.as_str(), rest) {
        ("run", [] | [_]) => {
            let lines: Box<dyn BufRead> = if let Some(file) = rest.first() {
                Box::new(BufReader::new(File::open(file)?))
            } else {
                Box::new(io::stdin().lock())
            };
            for line in lines.lines() {
                let line = line?;
                if line.trim().is_empty() {
                    continue;
                }
                let request: Request = serde_json::from_str(&line)?;
                println!("{}", serde_json::to_string(&store.submit(&request)?)?);
            }
        }
        ("preview", [file]) => {
            let request: Request = serde_json::from_reader(File::open(file)?)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&store.preview(&request)?)?
            );
        }
        ("snapshot", [file]) => store.snapshot(Path::new(file))?,
        ("ledger", []) => {
            for event in store.venue().core().events() {
                println!("{}", serde_json::to_string(event)?);
            }
        }
        ("inspect", []) => {
            let core = store.venue().core();
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "sequence":store.sequence(),"time":store.venue().now(),"revision":core.revision(),
                    "accounts":core.accounts(),"markets":core.markets(),"health":store.monitor().health,
                    "insurance":core.insurance(),"fees":core.fees(),"uncovered":core.uncovered()
                }))?
            );
        }
        ("verify", []) => {
            let full =
                perp_platform::monitor::Monitor::rebuild(store.venue().core(), store.venue().now());
            if full.health != store.monitor().health {
                return Err("indexed and full risk disagree".into());
            }
            println!(
                "verified {} request receipts and {} account evaluations",
                store.sequence(),
                full.health.len()
            );
        }
        _ => return Err("invalid command or argument count".into()),
    }
    Ok(())
}
