//! Serves the made-up catalogue of the tests, to look at the page.
//!
//! `cargo run -p silene-server --example demo -- [port]`

#[path = "../tests/public/catalogue.rs"]
mod catalogue;

use silene_server::{AppState, Settings, public_router, serve};
use silene_store::Store;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let port = std::env::args().nth(1).map_or(Ok(7453), |p| p.parse())?;
    let folder = tempfile::tempdir()?;
    let store = Store::open(folder.path().join("silene.db"))?;
    let mut settings = Settings {
        per_minute: 0,
        ..Settings::default()
    };
    settings.site.base_url = format!("http://127.0.0.1:{port}");
    settings.site.name = "Musée et archives de Kervenec".to_owned();
    settings.sources = [
        ("musee", "Musée de Kervenec"),
        ("bibliotheque", "Médiathèque du port"),
        ("photo", "Photothèque municipale"),
        ("archives", "Archives municipales"),
    ]
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .into();
    store.set_serving(true)?;
    catalogue::fill(&store);
    let router = public_router(AppState::new(store, settings)?);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    println!("http://{}", listener.local_addr()?);
    let stop = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    serve(listener, router, stop).await?;
    Ok(())
}
