use webfold_view::{
    cdp,
    engine::Engine,
    fetch::hop_guard::{set_destination_policy, DestinationPolicy},
};
#[tokio::main(flavor = "current_thread")]
async fn main() {
    set_destination_policy(DestinationPolicy { loopback: true });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    println!("{}", listener.local_addr().unwrap());
    cdp::serve_listener(Engine::new(), listener).await;
}
