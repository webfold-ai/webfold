use chromiumoxide::browser::Browser;
use futures::StreamExt;
use std::time::Duration;
#[tokio::main]
async fn main() {
    let ws = std::env::args().nth(1).unwrap();
    let (mut browser, mut handler) = Browser::connect(ws).await.unwrap();
    tokio::spawn(async move { while let Some(h) = handler.next().await { if let Err(e) = h { eprintln!("handler err: {e}"); } } });
    println!("version {:?}", browser.version().await.map(|v| v.product));
    let r = tokio::time::timeout(Duration::from_secs(6), browser.new_page("about:blank")).await;
    match r { Ok(Ok(p)) => println!("page ok {:?}", p.url().await), Ok(Err(e)) => println!("page err {e}"), Err(_) => println!("page timeout") }
    let pages = tokio::time::timeout(Duration::from_secs(3), browser.pages()).await;
    println!("pages {:?}", pages.map(|p| p.map(|v| v.len())));
}
