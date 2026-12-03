//! Reader for content-addressed SPIR-V to MSL shader manifests.
//! Compatible with Mandy-MacOS shaderc_msl manifest v2/v3.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MslEntryKind { Vertex, Fragment, Kernel, Mesh, Unknown }

impl MslEntryKind {
    fn parse(value: &str) -> Self {
        match value { "vertex" => Self::Vertex, "fragment" => Self::Fragment, "kernel" => Self::Kernel, "mesh" => Self::Mesh, _ => Self::Unknown }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MslShaderEntry {
    pub name: String,
    pub key: String,
    pub stage: String,
    pub entry: MslEntryKind,
    pub metallib: PathBuf,
    pub push_buffer: Option<u32>,
    pub tables: Vec<(u32, u32)>,
    pub vertex_as_kernel: bool,
    pub passes: Vec<String>,
    pub descriptor_arrays: Vec<(u32, u32)>,
    pub mesh_route: Option<String>,
    pub cs_route: Option<String>,
    pub x_buf_words: Option<u32>,
    pub x_buf_buffer: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MslShaderCatalog { root: PathBuf, entries: Vec<MslShaderEntry> }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MslCatalogError { pub line: usize, pub message: String }

impl std::fmt::Display for MslCatalogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "MSL manifest line {}: {}", self.line, self.message)
    }
}
impl std::error::Error for MslCatalogError {}

impl MslShaderCatalog {
    /// Parse a manifest, resolving its optional root header against manifest_dir.
    pub fn parse(contents: &str, manifest_dir: impl AsRef<Path>) -> Result<Self, MslCatalogError> {
        let manifest_dir = manifest_dir.as_ref();
        let mut root = manifest_dir.to_path_buf();
        let mut entries = Vec::new();

        for (index, line) in contents.lines().enumerate() {
            let line_number = index + 1;
            if line.is_empty() { continue; }
            if line.starts_with('#') && !line.contains('\t') {
                if let Some((_, value)) = line.split_once("root=") {
                    let value = value.trim();
                    if !value.is_empty() {
                        let candidate = PathBuf::from(value);
                        root = if candidate.is_absolute() { candidate } else { manifest_dir.join(candidate) };
                    }
                }
                continue;
            }

            let c: Vec<&str> = line.split('\t').collect();
            if c.len() < 9 {
                return Err(MslCatalogError { line: line_number, message: format!("expected at least 9 columns, got {}", c.len()) });
            }
            let number = |value: &str, field: &str| -> Result<Option<u32>, MslCatalogError> {
                if value == "-" || value.is_empty() { return Ok(None); }
                value.parse::<u32>().map(Some).map_err(|_| MslCatalogError { line: line_number, message: format!("invalid {field}: {value}") })
            };
            let pairs = |value: &str, separator: char| -> Result<Vec<(u32, u32)>, MslCatalogError> {
                if value == "-" || value.is_empty() { return Ok(Vec::new()); }
                value.split(separator).map(|item| {
                    let (a, b) = item.split_once(':').ok_or_else(|| MslCatalogError { line: line_number, message: format!("invalid pair: {item}") })?;
                    let a = a.parse::<u32>().map_err(|_| MslCatalogError { line: line_number, message: format!("invalid pair index: {a}") })?;
                    let b = b.parse::<u32>().map_err(|_| MslCatalogError { line: line_number, message: format!("invalid pair value: {b}") })?;
                    Ok((a, b))
                }).collect()
            };
            let optional_text = |column: usize| c.get(column).copied().filter(|v| *v != "-" && !v.is_empty()).map(str::to_owned);
            let passes = if c[8] == "-" || c[8].is_empty() { Vec::new() } else { c[8].split(',').map(str::to_owned).collect() };
            // Manifest entries are relative to the configured catalog root.
            // Reject absolute paths and parent traversal so a malformed or
            // untrusted manifest cannot escape the shader cache directory.
            let metallib = PathBuf::from(c[4]);
            if metallib.is_absolute() || metallib.components().any(|part| matches!(part, std::path::Component::ParentDir | std::path::Component::RootDir | std::path::Component::Prefix(_))) {
                return Err(MslCatalogError { line: line_number, message: "metallib path must stay inside the catalog root".to_owned() });
            }
            entries.push(MslShaderEntry {
                name: c[0].to_owned(), key: c[1].to_owned(), stage: c[2].to_owned(),
                entry: MslEntryKind::parse(c[3]), metallib,
                push_buffer: number(c[5], "push buffer")?, tables: pairs(c[6], ',')?,
                vertex_as_kernel: c[7] == "1", passes,
                descriptor_arrays: pairs(c.get(9).copied().unwrap_or("-"), ',')?,
                mesh_route: optional_text(10), cs_route: optional_text(26),
                x_buf_words: c.get(27).copied().map(|v| number(v, "x_buf_words")).transpose()?.flatten(),
                x_buf_buffer: c.get(28).copied().map(|v| number(v, "x_buf_buffer")).transpose()?.flatten(),
            });
        }
        Ok(Self { root, entries })
    }

    pub fn root(&self) -> &Path { &self.root }
    pub fn entries(&self) -> &[MslShaderEntry] { &self.entries }
    pub fn find(&self, name: &str) -> Option<&MslShaderEntry> { self.entries.iter().find(|e| e.name == name) }
    pub fn metallib_path(&self, entry: &MslShaderEntry) -> PathBuf { self.root.join(&entry.metallib) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_manifest_rows_and_root() {
        let text = concat!(
            "# shaderc_msl manifest v3 root=lib\n",
            "# columns\n",
            "#FHash_1\tk1\tps\tfragment\tcas/a.metallib\t4\t0:1,1:2\t0\tspv_pass\t1:3\t-\n",
            "mesh_shader\tk2\tms\tmesh\tcas/b.metallib\t-\t-\t1\t-\t-\tmesh_as_compute\n",
            "compute\tk3\tcs\tkernel\tcas/c.metallib\t2\t3:4\t0\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\tx_buf_device\t2151\t0\n"
        );
        let catalog = MslShaderCatalog::parse(text, "/build/shaders").unwrap();
        assert_eq!(catalog.root(), Path::new("/build/shaders/lib"));
        assert_eq!(catalog.entries().len(), 3);
        let pixel = catalog.find("#FHash_1").unwrap();
        assert_eq!(pixel.entry, MslEntryKind::Fragment);
        assert_eq!(pixel.push_buffer, Some(4));
        assert_eq!(pixel.tables, vec![(0, 1), (1, 2)]);
        assert_eq!(pixel.descriptor_arrays, vec![(1, 3)]);
        assert_eq!(catalog.metallib_path(pixel), Path::new("/build/shaders/lib/cas/a.metallib"));
        assert_eq!(catalog.find("mesh_shader").unwrap().mesh_route.as_deref(), Some("mesh_as_compute"));
        let compute = catalog.find("compute").unwrap();
        assert_eq!(compute.cs_route.as_deref(), Some("x_buf_device"));
        assert_eq!(compute.x_buf_words, Some(2151));
        assert_eq!(compute.x_buf_buffer, Some(0));
    }

    #[test]
    fn rejects_malformed_rows_without_panicking() {
        assert!(MslShaderCatalog::parse("name\tkey\tstage\n", ".").unwrap_err().message.contains("at least 9"));
        let bad = "name\tkey\tps\tfragment\ta.metallib\tbad\t-\t0\t-\n";
        assert!(MslShaderCatalog::parse(bad, ".").unwrap_err().message.contains("push buffer"));
        let pair = "name\tkey\tps\tfragment\ta.metallib\t-\tbroken\t0\t-\n";
        assert!(MslShaderCatalog::parse(pair, ".").unwrap_err().message.contains("invalid pair"));
        let traversal = "name\tkey\tps\tfragment\t../outside.metallib\t-\t-\t0\t-\n";
        assert!(MslShaderCatalog::parse(traversal, ".").unwrap_err().message.contains("inside the catalog root"));
        let absolute = "name\tkey\tps\tfragment\t/tmp/outside.metallib\t-\t-\t0\t-\n";
        assert!(MslShaderCatalog::parse(absolute, ".").unwrap_err().message.contains("inside the catalog root"));
    }
}
