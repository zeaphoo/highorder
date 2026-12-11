//! Build artifacts: one file containing the sources of a validated input.
//!
//! `highorder build` compiles the input once to prove it is valid, then writes
//! a versioned artifact. The artifact currently embeds the sources instead of
//! serialized bytecode; loading it goes through the same compiler and VM, so a
//! round-trip is exactly the source build. Serializing `Unit` is a later
//! format revision, and the `version` field is what makes that change possible
//! without guessing whether a file is old.
//!
//! The artifact is JSON on purpose: it is inspectable, diffable, and needs no
//! extra dependency. It is an **input bundle**, not a cache: editing a source
//! after building cannot silently change what the artifact runs.
//!
//! The field-level format is `docs/hola/artifact.md`; this file and that
//! document must change together.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::source;

/// The value of `format` in every artifact.
pub const FORMAT: &str = "highorder-artifact";
/// The artifact layout this build reads and writes.
pub const VERSION: u32 = 2;
/// The extension used when `--output` is omitted.
pub const EXTENSION: &str = "hob";

#[derive(Debug, Serialize, Deserialize)]
struct Artifact {
    format: String,
    version: u32,
    /// The directory relative `Serve.website` / `Serve.static` paths use.
    base: String,
    /// The build-time summary; not needed to execute, but useful when a file
    /// is copied around or inspected.
    programs: Vec<String>,
    pages: Vec<String>,
    services: Vec<String>,
    migrations: Vec<String>,
    sources: Vec<ArtifactSource>,
    /// v2: the compiled units and declarations. v1 files have no such field.
    #[serde(default)]
    compiled: Option<hola_compiler::CompiledFile>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ArtifactSource {
    name: String,
    source: String,
}

/// What `highorder build` wrote.
#[derive(Debug, Clone)]
pub struct ArtifactReport {
    pub sources: usize,
    pub programs: usize,
    pub pages: usize,
    pub services: usize,
    pub migrations: usize,
    pub bytes: usize,
}

/// The default output path for an input (`app.hola` -> `app.hob`).
pub fn default_path(input: &Path) -> PathBuf {
    input.with_extension(EXTENSION)
}

/// Whether `path` looks like a build artifact.
#[inline]
pub fn is_artifact(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension == EXTENSION)
}

/// Compile and write an artifact for `input`.
pub fn build(input: &Path, output: &Path) -> Result<ArtifactReport, String> {
    let inputs = source::load_input(input)?;
    let compiled = hola_compiler::compile_sources(&inputs, &crate::functions::standard())
        .map_err(|error| error.render_sources(&inputs))?;

    let artifact = Artifact {
        format: FORMAT.to_owned(),
        version: VERSION,
        base: base_of(input).display().to_string(),
        programs: compiled
            .programs
            .iter()
            .filter(|program| !program.is_synthetic())
            .map(|program| program.entry().to_owned())
            .collect(),
        pages: compiled
            .pages
            .iter()
            .map(|page| page.name.clone())
            .collect(),
        services: compiled
            .services
            .iter()
            .map(|service| format!("{} {}", service.method, service.path))
            .collect(),
        migrations: compiled
            .migrations
            .iter()
            .map(|migration| migration.name.clone())
            .collect(),
        sources: inputs
            .iter()
            .map(|(name, source)| ArtifactSource {
                name: name.clone(),
                source: source.clone(),
            })
            .collect(),
        compiled: Some(compiled),
    };

    let bytes = serde_json::to_vec_pretty(&artifact).map_err(|error| error.to_string())?;
    write_atomic(output, &bytes)?;

    Ok(ArtifactReport {
        sources: artifact.sources.len(),
        programs: artifact.programs.len(),
        pages: artifact.pages.len(),
        services: artifact.services.len(),
        migrations: artifact.migrations.len(),
        bytes: bytes.len(),
    })
}

/// What loading an input produces: sources for diagnostics and the compiled
/// units the runtime will actually execute.
pub struct LoadedInput {
    pub sources: Vec<(String, String)>,
    pub compiled: hola_compiler::CompiledFile,
}

/// Load an input, using serialized units when the file is a v2 artifact.
///
/// A source file or directory, and a v1 artifact, are compiled here. A v2
/// artifact is not recompiled: its `compiled` field is authoritative, which is
/// what makes editing a source after `highorder build` unable to change what
/// the artifact runs.
pub fn load_compiled(
    path: &Path,
    registry: &hola_compiler::FunctionRegistry,
) -> Result<LoadedInput, String> {
    if !is_artifact(path) {
        let sources = source::load_input(path)?;
        let compiled = hola_compiler::compile_sources(&sources, registry)
            .map_err(|error| error.render_sources(&sources))?;
        return Ok(LoadedInput { sources, compiled });
    }

    let artifact = read(path)?;
    let sources = artifact
        .sources
        .iter()
        .map(|source| (source.name.clone(), source.source.clone()))
        .collect::<Vec<_>>();

    if artifact.version == 1 {
        let compiled = hola_compiler::compile_sources(&sources, registry)
            .map_err(|error| error.render_sources(&sources))?;
        return Ok(LoadedInput { sources, compiled });
    }

    let Some(mut compiled) = artifact.compiled else {
        return Err(format!(
            "{}: artifact version 2 has no compiled units",
            path.display()
        ));
    };

    // Indexes are derived data and are skipped by the unit's serde impl.
    for program in &mut compiled.programs {
        program.unit.rebuild_indexes();
    }

    Ok(LoadedInput { sources, compiled })
}

/// Read the sources embedded in an artifact.
pub fn load_sources(path: &Path) -> Result<Vec<(String, String)>, String> {
    let artifact = read(path)?;
    Ok(artifact
        .sources
        .into_iter()
        .map(|source| (source.name, source.source))
        .collect())
}

/// The base directory stored in an artifact.
pub fn load_base(path: &Path) -> Result<PathBuf, String> {
    Ok(PathBuf::from(read(path)?.base))
}

/// The directory relative `Serve` paths use for a source input.
///
/// A directory input is its own base; a file input uses its parent. This is the
/// same rule the server used before artifacts existed, shared here so a
/// `.hola` file and its `.hob` artifact resolve `from:` identically.
pub fn base_of(input: &Path) -> PathBuf {
    if input.is_dir() {
        return input.to_path_buf();
    }

    input
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf()
}

fn read(path: &Path) -> Result<Artifact, String> {
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let artifact: Artifact = serde_json::from_str(&text)
        .map_err(|error| format!("{}: not a HighOrder artifact: {error}", path.display()))?;

    if artifact.format != FORMAT {
        return Err(format!(
            "{}: not a HighOrder artifact (format `{}`)",
            path.display(),
            artifact.format
        ));
    }

    if !matches!(artifact.version, 1 | VERSION) {
        return Err(format!(
            "{}: artifact version {} is not supported (expected 1 or {})",
            path.display(),
            artifact.version,
            VERSION
        ));
    }

    if artifact.version == VERSION && artifact.compiled.is_none() {
        return Err(format!(
            "{}: artifact version 2 has no compiled units",
            path.display()
        ));
    }

    if artifact.sources.is_empty() {
        return Err(format!("{}: artifact has no sources", path.display()));
    }

    Ok(artifact)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    let name = path
        .file_name()
        .ok_or_else(|| format!("{}: output has no file name", path.display()))?;

    let temporary = parent.join(format!(
        ".{}.{}.tmp",
        name.to_string_lossy(),
        std::process::id()
    ));

    std::fs::write(&temporary, bytes)
        .map_err(|error| format!("{}: {error}", temporary.display()))?;

    std::fs::rename(&temporary, path).map_err(|error| {
        let _ = std::fs::remove_file(&temporary);
        format!("{}: {error}", path.display())
    })
}

/// A short summary line for the CLI.
pub fn render_report(input: &Path, output: &Path, report: &ArtifactReport) -> String {
    format!(
        "built {} -> {} ({} sources, {} programs, {} pages, {} services, {} migrations, {} bytes)",
        input.display(),
        output.display(),
        report.sources,
        report.programs,
        report.pages,
        report.services,
        report.migrations,
        report.bytes
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::{run_file_with_console, RunOptions};
    use hola_bytecode::shared::Shared;
    use hola_system::MemoryConsole;

    fn temp_dir(name: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "highorder-artifact-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        directory
    }

    #[test]
    fn a_built_artifact_round_trips_through_the_console() {
        let directory = temp_dir("roundtrip");
        let source = directory.join("app.hola");
        std::fs::write(
            &source,
            r#"Program { ConsoleOut { text: "from artifact" } }"#,
        )
        .unwrap();
        let artifact = default_path(&source);

        let report = build(&source, &artifact).expect("artifact should build");
        assert_eq!(report.sources, 1);
        assert_eq!(report.programs, 1);
        assert!(report.bytes > 0);

        let runtime = tokio::runtime::Runtime::new().unwrap();
        let console = Shared::new(MemoryConsole::new());
        runtime
            .block_on(run_file_with_console(
                RunOptions {
                    file: &artifact,
                    program: None,
                    session: None,
                    store: None,
                },
                console.clone(),
            ))
            .expect("artifact should run");

        assert_eq!(console.borrow().unwrap().output(), "from artifact\n");
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn the_artifact_records_its_base_and_rejects_a_future_version() {
        let directory = temp_dir("version");
        let source = directory.join("app.hola");
        std::fs::write(&source, r#"Program { ConsoleOut { text: "x" } }"#).unwrap();
        let artifact = default_path(&source);
        build(&source, &artifact).unwrap();

        assert_eq!(load_base(&artifact).unwrap(), directory);

        let text = std::fs::read_to_string(&artifact).unwrap();
        let text = text.replace("\"version\": 2", "\"version\": 99");
        std::fs::write(&artifact, text).unwrap();

        let error = load_sources(&artifact).unwrap_err();
        assert!(error.contains("version 99"), "{error}");
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn an_artifact_runs_its_units_after_the_source_changes() {
        let directory = temp_dir("frozen");
        let source = directory.join("app.hola");
        std::fs::write(&source, r#"Program { ConsoleOut { text: "built" } }"#).unwrap();
        let artifact = default_path(&source);
        build(&source, &artifact).expect("artifact should build");

        // The artifact is authoritative: editing the source afterwards must not
        // change what it runs.
        std::fs::write(&source, r#"Program { ConsoleOut { text: "edited" } }"#).unwrap();

        let runtime = tokio::runtime::Runtime::new().unwrap();
        let console = Shared::new(MemoryConsole::new());
        runtime
            .block_on(run_file_with_console(
                RunOptions {
                    file: &artifact,
                    program: None,
                    session: None,
                    store: None,
                },
                console.clone(),
            ))
            .expect("artifact should run");

        assert_eq!(console.borrow().unwrap().output(), "built\n");
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn a_version_1_artifact_still_compiles_its_sources() {
        let directory = temp_dir("v1");
        let artifact = directory.join("app.hob");
        let source = r#"Program { ConsoleOut { text: "v1" } }"#;
        let json = serde_json::json!({
            "format": FORMAT,
            "version": 1,
            "base": directory.display().to_string(),
            "programs": ["main"],
            "pages": [],
            "services": [],
            "migrations": [],
            "sources": [{ "name": "app.hola", "source": source }],
        });
        std::fs::write(&artifact, serde_json::to_vec(&json).unwrap()).unwrap();

        let loaded = load_compiled(&artifact, &crate::functions::standard()).unwrap();
        assert_eq!(loaded.sources.len(), 1);
        assert!(loaded.compiled.has_user_program());

        let runtime = tokio::runtime::Runtime::new().unwrap();
        let console = Shared::new(MemoryConsole::new());
        runtime
            .block_on(run_file_with_console(
                RunOptions {
                    file: &artifact,
                    program: None,
                    session: None,
                    store: None,
                },
                console.clone(),
            ))
            .expect("v1 artifact should run");

        assert_eq!(console.borrow().unwrap().output(), "v1\n");
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn an_ordinary_json_file_is_not_an_artifact() {
        let directory = temp_dir("not-an-artifact");
        let path = directory.join("app.hob");
        std::fs::write(&path, r#"{"format":"something-else","version":1}"#).unwrap();

        let error = load_sources(&path).unwrap_err();
        assert!(error.contains("not a HighOrder artifact"), "{error}");
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn build_does_not_write_on_a_compile_error() {
        let directory = temp_dir("invalid");
        let source = directory.join("app.hola");
        std::fs::write(&source, "Program { ConsoleOut { text: {{ nope() }} } }").unwrap();
        let artifact = default_path(&source);

        let error = build(&source, &artifact).unwrap_err();
        assert!(error.contains("no function named `nope`"), "{error}");
        assert!(!artifact.exists());
        let _ = std::fs::remove_dir_all(directory);
    }
}
