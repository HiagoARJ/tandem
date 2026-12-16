fn main() {
    // `tauri::generate_context!` exige que `frontendDist` exista já na compilação. Num checkout
    // limpo (antes do `trunk build`) criamos um placeholder para `cargo build`/`cargo test`
    // funcionarem; o `cargo tauri build` roda o Trunk antes e substitui o conteúdo.
    let dist = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui/dist");
    if !dist.join("index.html").exists() {
        let _ = std::fs::create_dir_all(&dist);
        let _ = std::fs::write(
            dist.join("index.html"),
            "<!doctype html><meta charset=utf-8><title>Tandem</title>\
             <p style=\"font-family:sans-serif\">Interface não compilada. Rode <code>trunk build</code> em <code>ui/</code>.</p>",
        );
    }
    tauri_build::build()
}
