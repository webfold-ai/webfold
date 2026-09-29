//! watch_demo — ChangeWatch end-to-end + price-history ledger check.
//!
//!   cargo run -q -p webfold --example watch_demo <url> [<alert-file>]
//!
//! Runs ONE watch check against a URL (the scheduler loop is a shell/while around this
//! binary, or a future fold worker): fetch → diff → classify → notify (writes the alert
//! line) and prints the price-history view of the tcofold ledger.
//!
//! Demonstrates the changedetection-analogue in fold:
//!   webfold::watch::WatchState::check()  → ChangeKind + RecordDiff
//!   webfold::watch::notify()             → alert sink (file/stdout)
//!   tcofold::price::price_history()      → per-item price time series from the ledger

use webfold::fetch::native::NativeFetcher;
use webfold::watch::{notify, WatchState};

#[tokio::main]
async fn main() {
    let url = std::env::args().nth(1).unwrap_or_else(|| {
        "https://www.ebay.com.au/sch/i.html?_nkw=minisforum+ms-01+10gbe&_udhi=1200".to_string()
    });
    let alert_file = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "tcofold/data/alerts.log".to_string());

    let mut watch = WatchState::new(&url);
    let fetcher = NativeFetcher::new();
    match watch.check(&fetcher).await {
        Ok(ev) => {
            // alert sink → file (append) + stdout
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&alert_file)
                .expect("open alert file");
            let _ = notify(&ev, &mut f);
            let mut stdout = std::io::stdout();
            let _ = notify(&ev, &mut stdout);
            println!("  state: {:?} (checks={})", ev.kind.label(), watch.checks);
            println!(
                "  diff : +{} / -{} / modified {} lines",
                ev.diff.added.len(),
                ev.diff.removed.len(),
                ev.diff.modified.len()
            );
        }
        Err(e) => {
            eprintln!("watch error: {e}");
            std::process::exit(1);
        }
    }

    // price-history view from the tcofold ledger (if present)
    let ledger = std::path::Path::new("tcofold/data/observations.homelab");
    if ledger.exists() {
        let histories = tcofold::price::price_history(ledger);
        let drops = tcofold::price::dropped_items(ledger);
        println!(
            "\n  price ledger: {} items with price history, {} dropped (relisted cheaper)",
            histories.len(),
            drops.len()
        );
        for h in drops.iter().take(5) {
            println!(
                "    DROP {} AU${:.2} → AU${:.2} ({} observations) {}",
                h.item_id,
                h.first(),
                h.last(),
                h.n(),
                h.title.chars().take(40).collect::<String>()
            );
        }
    } else {
        println!("\n  (no observations ledger at {})", ledger.display());
    }
}
