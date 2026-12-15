use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    sources: BTreeMap<String, String>,
    output: BTreeMap<String, String>,
}

type Check<T> = Result<T, Box<dyn std::error::Error>>;

fn files(root: &Path, directory: &Path, output: &mut BTreeSet<String>) -> Check<()> {
    for entry in fs::read_dir(root.join(directory))? {
        let entry = entry?;
        let relative = directory.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            files(root, &relative, output)?;
        } else if kind.is_file() {
            output.insert(
                relative
                    .to_str()
                    .ok_or("non-UTF-8 frontend path")?
                    .replace('\\', "/"),
            );
        } else {
            return Err(format!("non-regular frontend path: {}", relative.display()).into());
        }
    }
    Ok(())
}

fn verify(
    root: &Path,
    expected_paths: &BTreeSet<String>,
    hashes: &BTreeMap<String, String>,
) -> Check<()> {
    if !expected_paths.iter().eq(hashes.keys()) {
        return Err("frontend inventory differs from the build manifest".into());
    }
    for (relative, expected) in hashes {
        let path = root.join(relative);
        if !fs::symlink_metadata(&path)?.is_file() {
            return Err(format!("non-regular frontend file: {relative}").into());
        }
        let bytes = fs::read(path)?;
        let mut digest = String::with_capacity(64);
        for byte in Sha256::digest(&bytes) {
            write!(digest, "{byte:02x}")?;
        }
        if bytes.is_empty() || digest != *expected {
            return Err(format!("empty, stale, or modified frontend file: {relative}").into());
        }
    }
    Ok(())
}

fn asset_mime(path: &str) -> Option<&'static str> {
    let name = path.strip_prefix("assets/")?;
    let (stem, extension) = name.rsplit_once('.')?;
    if stem.len() < 10
        || stem.as_bytes()[stem.len() - 9] != b'-'
        || !stem
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return None;
    }
    match extension {
        "js" => Some("text/javascript; charset=utf-8"),
        "css" => Some("text/css; charset=utf-8"),
        "png" => Some("image/png"),
        _ => None,
    }
}

fn generate(frontend: &Path, destination: &Path) -> Check<()> {
    let dist = frontend.join("dist");
    let manifest: Manifest =
        serde_json::from_slice(&fs::read(dist.join(".vite/nightjar-assets.json"))?)?;
    let mut sources = [
        ".npmrc",
        ".nvmrc",
        "package.json",
        "package-lock.json",
        "index.html",
        "tsconfig.json",
        "vite.config.ts",
        "scripts/build.mjs",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    for name in ["src", "licenses"] {
        if !fs::symlink_metadata(frontend.join(name))?.is_dir() {
            return Err(format!("non-directory frontend input: {name}").into());
        }
        files(frontend, Path::new(name), &mut sources)?;
    }
    verify(frontend, &sources, &manifest.sources)?;
    for name in ["", ".vite", "assets"] {
        if !fs::symlink_metadata(dist.join(name))?.is_dir() {
            return Err(format!("non-directory frontend output: {name}").into());
        }
    }
    let mut paths = BTreeSet::new();
    files(&dist, Path::new(""), &mut paths)?;
    paths.remove(".vite/license.md");
    paths.remove(".vite/nightjar-assets.json");
    verify(&dist, &paths, &manifest.output)?;
    let mut code = String::new();
    let index = "index.html";
    let notice = ".vite/frontend-notices.txt";
    if !paths.remove(index) || !paths.remove(notice) {
        return Err("missing frontend shell or redistribution notices".into());
    }
    for (name, relative) in [("INDEX", index), ("NOTICES", notice)] {
        writeln!(
            code,
            "const {name}: &[u8] = include_bytes!({:?});",
            dist.join(relative)
        )?;
    }
    writeln!(code, "pub(super) const ASSETS: &[(&str, &str, &[u8])] = &[")?;
    let mut types = BTreeSet::new();
    for path in paths {
        let mime =
            asset_mime(&path).ok_or_else(|| format!("unexpected frontend output: {path}"))?;
        types.insert(mime);
        writeln!(
            code,
            "    ({:?}, {mime:?}, include_bytes!({:?})),",
            format!("/{path}"),
            dist.join(path)
        )?;
    }
    if types.len() != 3 {
        return Err("frontend output must contain JavaScript, CSS and a PNG".into());
    }
    code.push_str("];\n");
    fs::write(destination, code)?;
    Ok(())
}

fn main() {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("crate directory"))
        .join("../../frontend");
    for path in [
        ".npmrc",
        ".nvmrc",
        "package.json",
        "package-lock.json",
        "index.html",
        "tsconfig.json",
        "vite.config.ts",
        "scripts/build.mjs",
        "src",
        "licenses",
        "dist",
    ] {
        println!("cargo:rerun-if-changed={}", root.join(path).display());
    }
    let destination =
        PathBuf::from(env::var_os("OUT_DIR").expect("build output")).join("frontend.rs");
    if let Err(error) = generate(&root, &destination) {
        panic!(
            "Frontend assets unavailable or stale: {error}. Run npm ci and npm run build in frontend/."
        );
    }
}
