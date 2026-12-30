//! Says what is behind an address. Free of charge: no model is asked anything.
//!
//! ```sh
//! cargo run -p blinkcode-models --example look -- localhost:11434
//! LOOK_KEY=… cargo run -p blinkcode-models --example look -- https://llm.example.com
//! ```

#![allow(clippy::print_stdout)]

use std::collections::BTreeMap;

use blinkcode_models::look::{Asked, look_at, read_address};
use blinkcode_net::{Net, Settings};
use blinkcode_protocol::Secret;

#[tokio::main]
async fn main() {
    let typed = std::env::args().nth(1).unwrap_or_default();
    let key = std::env::var("LOOK_KEY").ok().filter(|key| !key.is_empty()).map(Secret::new);
    let net = Net::new(Settings::default());
    let looked = async {
        let base_url = read_address(&typed)?;
        let (headers, query) = (BTreeMap::new(), BTreeMap::new());
        look_at(&Asked { base_url, key, key_header: None, headers, query, format: None }, &net).await
    };
    match looked.await {
        Err(trouble) => println!("{:?}: {trouble}", trouble.kind),
        Ok(seen) => {
            println!("{:#?}", seen.endpoint);
            let names: Vec<&str> = seen.models.iter().map(|model| model.id.as_str()).take(5).collect();
            println!("{} models, such as {}", seen.models.len(), names.join(", "));
            for note in seen.notes {
                println!("{:?}: {note}", note.kind);
            }
        }
    }
}
