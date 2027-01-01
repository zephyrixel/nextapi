use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_EMBED_WEB");
    let mut source = String::from("&[");
    if env::var_os("CARGO_FEATURE_EMBED_WEB").is_some() {
        let dist = PathBuf::from("../../web/dist")
            .canonicalize()
            .expect("run bun run build before embedding");
        println!("cargo:rerun-if-changed={}", dist.display());
        let mut assets: Vec<_> = fs::read_dir(dist.join("assets"))
            .unwrap()
            .map(|f| f.unwrap().path())
            .collect();
        assets.sort();
        assets.push(dist.join("index.html"));
        for path in assets {
            let url = path.strip_prefix(&dist).unwrap().to_string_lossy();
            let mime = match path.extension().and_then(|v| v.to_str()) {
                Some("html") => "text/html; charset=utf-8",
                Some("css") => "text/css",
                Some("js") => "text/javascript",
                _ => continue,
            };
            source.push_str(&format!(
                "(\"/{url}\", {mime:?}, include_bytes!({path:?})),"
            ));
        }
    }
    source.push(']');
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("assets.rs"),
        source,
    )
    .unwrap();
}
