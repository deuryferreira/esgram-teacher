//! `esgram-dict fetch`: descarga las fuentes fijadas en `SOURCES.toml` y verifica su SHA-256.

use std::error::Error;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use serde::Deserialize;

use sha2::{Digest, Sha256};

use crate::lang::Spec;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Debug, Deserialize)]
struct Manifest {
    source: Vec<Source>,
}

#[derive(Debug, Deserialize)]
struct Source {
    name: String,
    url: String,
    sha256: String,
    file: String,
    /// Archivos a extraer si la fuente es un zip (`.oxt`).
    #[serde(default)]
    extract: Vec<String>,
}

/// Ejecuta `fetch` con la raíz del repositorio `root`.
pub fn run(root: &Path, spec: &Spec) -> Result<()> {
    let manifest_path = root.join("data").join(spec.code).join("SOURCES.toml");
    let manifest: Manifest = toml::from_str(&fs::read_to_string(&manifest_path)?)?;
    let build_dir = root.join("data/build");
    fs::create_dir_all(&build_dir)?;

    for source in &manifest.source {
        fetch_source(source, &build_dir)?;
    }
    Ok(())
}

fn fetch_source(source: &Source, build_dir: &Path) -> Result<()> {
    let target = build_dir.join(&source.file);

    let bytes = match fs::read(&target) {
        Ok(existing) if sha256_hex(&existing) == source.sha256 => {
            println!("[{}] ya descargado y verificado", source.name);
            existing
        }
        _ => {
            println!("[{}] descargando {}", source.name, source.url);
            let bytes = download(&source.url)?;
            let actual = sha256_hex(&bytes);
            if actual != source.sha256 {
                return Err(format!(
                    "[{}] SHA-256 no coincide: esperado {}, obtenido {actual}. No se escribió nada.",
                    source.name, source.sha256
                )
                .into());
            }
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&target, &bytes)?;
            println!("[{}] verificado ({} bytes)", source.name, bytes.len());
            bytes
        }
    };

    if !source.extract.is_empty() {
        let out_dir = build_dir.join(&source.name);
        extract_files(&bytes, &source.extract, &out_dir)?;
        println!("[{}] extraído en {}", source.name, out_dir.display());
    }
    Ok(())
}

fn download(url: &str) -> Result<Vec<u8>> {
    let mut response = ureq::get(url).call()?;
    Ok(response
        .body_mut()
        .with_config()
        .limit(64 * 1024 * 1024)
        .read_to_vec()?)
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn extract_files(zip_bytes: &[u8], wanted: &[String], out_dir: &Path) -> Result<()> {
    fs::create_dir_all(out_dir)?;
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes))?;
    for name in wanted {
        let mut entry = archive
            .by_name(name)
            .map_err(|e| format!("falta `{name}` en el zip: {e}"))?;
        let mut data = Vec::new();
        entry.read_to_end(&mut data)?;
        // Solo el nombre base: nunca se escribe fuera de `out_dir`.
        let dest: PathBuf = out_dir.join(Path::new(name).file_name().ok_or("nombre inválido")?);
        fs::write(dest, data)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_conocido() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn manifiestos_del_repo_son_validos_y_tienen_hashes() {
        let manifests = [
            include_str!("../../../data/es-419/SOURCES.toml"),
            include_str!("../../../data/en-US/SOURCES.toml"),
        ];
        for text in manifests {
            let manifest: Manifest = toml::from_str(text).unwrap();
            assert!(!manifest.source.is_empty());
            for s in &manifest.source {
                assert_eq!(s.sha256.len(), 64, "hash inválido en {}", s.name);
                assert!(s.url.starts_with("https://"), "URL no segura en {}", s.name);
            }
        }
    }

    #[test]
    fn las_fuentes_de_en_us_cubren_los_archivos_que_lee_build() {
        let manifest: Manifest =
            toml::from_str(include_str!("../../../data/en-US/SOURCES.toml")).unwrap();
        let spec = Spec::find("en-US").unwrap();
        for needed in [spec.aff, spec.dic, spec.freq] {
            assert!(
                manifest.source.iter().any(|s| s.file == needed),
                "SOURCES.toml no descarga {needed}"
            );
        }
    }
}
