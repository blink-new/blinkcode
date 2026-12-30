//! The list of a marketplace from a web address.

use std::time::Duration;

use blinkcode_net::{Net, Settings};

const LARGEST: usize = 4 << 20;
const PATIENCE: Duration = Duration::from_secs(30);

pub fn get(url: &str) -> Result<Vec<u8>, String> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
    let runtime = runtime.map_err(|error| error.to_string())?;
    let work = async { tokio::time::timeout(PATIENCE, read(url)).await };
    let done = runtime.block_on(work);
    done.unwrap_or_else(|_| Err(format!("{url} did not answer within {} seconds.", PATIENCE.as_secs())))
}

async fn read(url: &str) -> Result<Vec<u8>, String> {
    let net = Net::new(Settings::from_env());
    let client = net.client(url).await.map_err(|error| error.message)?;
    let mut answer = client.get(url).send().await.map_err(|error| net.explain(url, &error).message)?;
    if let Some(elsewhere) = net.redirected(&answer) {
        return Err(elsewhere.message);
    }
    if !answer.status().is_success() {
        return Err(format!("{url} answered with {}.", answer.status()));
    }
    let mut list = Vec::new();
    while let Some(piece) = answer.chunk().await.map_err(|error| net.explain(url, &error).message)? {
        list.extend_from_slice(&piece);
        if list.len() > LARGEST {
            return Err(format!("{url} is larger than {} MB, so it is no list of plugins.", LARGEST >> 20));
        }
    }
    Ok(list)
}
