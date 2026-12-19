//! Real-network checks against Spotware's servers. They need internet access
//! (outbound TCP 5035) so they are ignored by default:
//!
//! ```sh
//! cargo test -p copier-core --test live_smoke -- --ignored
//! ```
//!
//! No credentials are needed: `ProtoOAVersionReq` works before authentication.

use copier_core::{Client, ClientConfig, Environment};

async fn check(env: Environment) {
    let (client, _events) = Client::connect(env, ClientConfig::default()).await.expect("TLS connect");
    let version = client.version().await.expect("version request");
    assert!(!version.is_empty());
    println!("{env}: Open API proxy version {version}");
}

#[tokio::test]
#[ignore = "needs internet access"]
async fn demo_endpoint_answers_version() {
    check(Environment::Demo).await;
}

#[tokio::test]
#[ignore = "needs internet access"]
async fn live_endpoint_answers_version() {
    check(Environment::Live).await;
}
