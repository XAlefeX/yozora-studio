fn main() {
    // Chave do Google Lens (a mesma do Chrome): nunca no código-fonte nem no git.
    // Vem de YOZORA_LENS_KEY ou do arquivo `lens_key.txt` ao lado deste build.rs
    // (ignorado pelo .gitignore). Sem ela o tradutor usa o OCR local.
    println!("cargo:rerun-if-env-changed=YOZORA_LENS_KEY");
    let key_file = std::path::Path::new("lens_key.txt");
    if key_file.exists() {
        println!("cargo:rerun-if-changed=lens_key.txt");
    }
    if std::env::var("YOZORA_LENS_KEY").is_err()
        && let Ok(text) = std::fs::read_to_string(key_file)
    {
        let key = text.trim();
        if !key.is_empty() {
            println!("cargo:rustc-env=YOZORA_LENS_KEY={key}");
        }
    }
    tauri_build::build()
}
