//! Serves the made-up catalogue of the tests, to look at the page.
//!
//! `cargo run -p silene-server --example demo -- [port] [more]`; port 0 is any
//! free one. `more` short records are added, and fifty others are published
//! then withdrawn: enough for a harvester to turn pages. With `SILENE_FRONT` in
//! the environment it has no search page, as an installation at first.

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
        search_page: std::env::var_os("SILENE_FRONT").is_none(),
        ..Settings::default()
    };
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    settings.site.base_url = format!("http://{}", listener.local_addr()?);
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
    let more: u32 = std::env::args().nth(2).map_or(Ok(0), |n| n.parse())?;
    if more > 0 {
        for count in [more + 50, more] {
            let records = (0..count)
                .map(|n| catalogue::simple(&format!("lot/{n}"), &format!("Pièce n° {n} & co")));
            catalogue::full(&store, "lot", records);
        }
    }
    let router = public_router(AppState::new(store, settings)?);
    println!("http://{}", listener.local_addr()?);
    let stop = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    serve(listener, router, stop).await?;
    Ok(())
}
