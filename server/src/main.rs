//! The lekha-server binary. `README.md` has the environment variables.

#![forbid(unsafe_code)]

use std::env;
use std::io::Write;
use std::net::{SocketAddr, TcpListener};
use std::path::Path;
use std::process::exit;
use std::time::Duration;

use lekha_server::{Config, load_site, serve};

fn main() {
    // A panic message can hold text from a request. Print only the place.
    // The time comes first: the time of the engine stops at the panic, before this message.
    std::panic::set_hook(Box::new(|info| {
        lekha_server::note_panic();
        if let Some(place) = info.location() {
            let _ = writeln!(std::io::stderr(), "lekha-server: panic at {place}");
        }
    }));
    let addr = env::var("LEKHA_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".to_string());
    let addr: SocketAddr = match addr.parse() {
        Ok(addr) => addr,
        Err(error) => {
            eprintln!("lekha-server: LEKHA_ADDR {addr:?}: {error}");
            exit(2);
        }
    };
    let listener = match TcpListener::bind(addr) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("lekha-server: cannot listen on {addr}: {error}");
            exit(1);
        }
    };
    println!(
        "lekha-server: listening on {addr}, engine lekha {}",
        lekha::VERSION
    );
    // LEKHA_SITE_DIR: the built site (site/dist). The server then serves the same page as the project page.
    let site = match env::var_os("LEKHA_SITE_DIR") {
        None => Vec::new(),
        Some(dir) => match load_site(Path::new(&dir)) {
            Ok(files) if files.iter().any(|file| file.path == "/") => files,
            Ok(_) => {
                eprintln!("lekha-server: LEKHA_SITE_DIR {dir:?} has no index.html");
                exit(2);
            }
            Err(error) => {
                eprintln!("lekha-server: LEKHA_SITE_DIR {dir:?}: {error}");
                exit(1);
            }
        },
    };
    if !site.is_empty() {
        println!("lekha-server: serves {} files of the site", site.len());
    }
    let config = Config {
        allow_origin: env::var("LEKHA_ALLOW_ORIGIN").unwrap_or_default(),
        timeout: Duration::from_secs(5),
        log: true,
        site,
    };
    serve(listener, config);
}
