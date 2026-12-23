//! Looks at the first records of a source, as a preview would:
//! `cargo run --example look -- omeka_s https://… 3 [key=value…]`.
//! `SILENE_PROXY` and `SILENE_CA` set the proxy and its authority.

use silene_sources::config::{Connection, NoSecrets};
use silene_sources::http::{Cancel, Network};
use silene_sources::profiles::{Access, open};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [kind, address, n, options @ ..] = args.as_slice() else {
        eprintln!("look KIND ADDRESS NUMBER [OPTION=VALUE…]");
        return;
    };
    let options: serde_json::Map<String, serde_json::Value> = options
        .iter()
        .filter_map(|o| o.split_once('='))
        .map(|(k, v)| {
            (
                k.to_owned(),
                serde_json::from_str(v).unwrap_or_else(|_| v.into()),
            )
        })
        .collect();
    let connection = serde_json::json!({"kind": kind, "address": address, "options": options});
    let connection: Connection = match serde_json::from_value(connection) {
        Ok(c) => c,
        Err(e) => return eprintln!("{e}"),
    };
    let network = Network {
        proxy: std::env::var("SILENE_PROXY").ok(),
        ca_file: std::env::var_os("SILENE_CA").map(Into::into),
        ..Network::default()
    };
    let access = Access {
        network: &network,
        secrets: &NoSecrets,
        cancel: &Cancel::default(),
        today: None,
        folders: None,
        own: None,
    };
    let found = open(&connection, None, &access)
        .and_then(|c| c.look(n.parse().unwrap_or(3)))
        .map(|l| l.records);
    match found {
        Ok(records) => {
            for record in records {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&record).unwrap_or_default()
                );
            }
        }
        Err(failure) => println!("{failure:?}"),
    }
}
