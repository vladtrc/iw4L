pub mod bundle_zip;
pub mod certs;
pub mod dotenv;
pub mod fmt;
pub mod github;
pub mod licenses;
pub mod loc;
pub mod master;
pub mod mrs;
pub mod org;
pub mod perf_compare;
pub mod perfetto_query;
pub mod publish;
pub mod publish_check;
pub mod release;
pub mod server;
pub mod shell;
pub mod visual_golden;
pub mod windows;

use std::path::{Path, PathBuf};

pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask has a parent")
        .to_path_buf()
}

pub fn hr(title: &str) {
    println!("\n== {title} ==");
}
