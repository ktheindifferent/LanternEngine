use std::fs::{self, read_to_string};
use std::path::{Component, Path, PathBuf};

use super::*;
use crate::{AssetManifest, FileWatcher, VisualManifest, validate_visual_catalogs};

const WORLD_BUNDLE_MANIFEST_HEADER: &str = "lantern_world_bundle 1";
const MAX_WORLD_BUNDLE_MANIFEST_BYTES: u64 = 256 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldAssetBundlePaths {
    pub world: PathBuf,
    pub visuals: PathBuf,
    pub materials: PathBuf,
    pub textures: PathBuf,
    pub prefabs: Option<PathBuf>,
    pub environment: Option<PathBuf>,
    pub level: Option<PathBuf>,
}

impl WorldAssetBundlePaths {
    pub fn new(
        world: impl Into<PathBuf>,
        visuals: impl Into<PathBuf>,
        materials: impl Into<PathBuf>,
        textures: impl Into<PathBuf>,
    ) -> Self {
        Self {
            world: world.into(),
            visuals: visuals.into(),
            materials: materials.into(),
            textures: textures.into(),
            prefabs: None,
            environment: None,
            level: None,
        }
    }

    pub fn with_prefabs(mut self, prefabs: impl Into<PathBuf>) -> Self {
        self.prefabs = Some(prefabs.into());
        self
    }

    pub fn with_environment(mut self, environment: impl Into<PathBuf>) -> Self {
        self.environment = Some(environment.into());
        self
    }

    pub fn with_level(mut self, level: impl Into<PathBuf>) -> Self {
        self.level = Some(level.into());
        self
    }

    /// Loads a portable, project-owned world-bundle manifest.
    ///
    /// Every declared path is relative to the manifest's directory and may
    /// not traverse outside it. The returned paths are resolved filesystem
    /// paths ready for [`WorldAssetBundle::load`].
    pub fn load_manifest(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let metadata = fs::metadata(path).map_err(|error| {
            format!(
                "failed to inspect world bundle manifest '{}': {error}",
                path.display()
            )
        })?;
        if !metadata.is_file() || metadata.len() > MAX_WORLD_BUNDLE_MANIFEST_BYTES {
            return Err(format!(
                "world bundle manifest must be a file no larger than {} KiB: {}",
                MAX_WORLD_BUNDLE_MANIFEST_BYTES / 1024,
                path.display()
            ));
        }
        let source = fs::read_to_string(path).map_err(|error| {
            format!(
                "failed to read world bundle manifest '{}': {error}",
                path.display()
            )
        })?;
        let base = path.parent().unwrap_or_else(|| Path::new(""));
        Self::parse_manifest(&source, base).map_err(|error| {
            format!(
                "invalid world bundle manifest '{}': {error}",
                path.display()
            )
        })
    }

    /// Parses a versioned manifest and resolves its safe relative paths below
    /// `base`. Blank lines and `#` comments remain forward-compatible trivia.
    pub fn parse_manifest(source: &str, base: &Path) -> Result<Self, String> {
        let mut lines = source.lines();
        if lines.next().map(str::trim) != Some(WORLD_BUNDLE_MANIFEST_HEADER) {
            return Err(format!("expected header '{WORLD_BUNDLE_MANIFEST_HEADER}'"));
        }
        let mut world = None;
        let mut visuals = None;
        let mut materials = None;
        let mut textures = None;
        let mut prefabs = None;
        let mut environment = None;
        let mut level = None;
        for (index, line) in lines.enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, value) = line.split_once(char::is_whitespace).ok_or_else(|| {
                format!("line {} must contain a field and relative path", index + 2)
            })?;
            let path = safe_bundle_relative_path(value.trim(), index + 2)?;
            let destination = match key {
                "world" => &mut world,
                "visuals" => &mut visuals,
                "materials" => &mut materials,
                "textures" => &mut textures,
                "prefabs" => &mut prefabs,
                "environment" => &mut environment,
                "level" => &mut level,
                _ => return Err(format!("line {} has unknown field '{key}'", index + 2)),
            };
            if destination.replace(base.join(path)).is_some() {
                return Err(format!("line {} repeats field '{key}'", index + 2));
            }
        }
        Ok(Self {
            world: required_bundle_field(world, "world")?,
            visuals: required_bundle_field(visuals, "visuals")?,
            materials: required_bundle_field(materials, "materials")?,
            textures: required_bundle_field(textures, "textures")?,
            prefabs,
            environment,
            level,
        })
    }

    /// Serializes this path set relative to `base` for a portable project
    /// manifest. Paths outside `base` are rejected rather than rewritten.
    pub fn to_manifest(&self, base: &Path) -> Result<String, String> {
        let mut output = format!("{WORLD_BUNDLE_MANIFEST_HEADER}\n");
        push_manifest_path(&mut output, "world", &self.world, base)?;
        push_manifest_path(&mut output, "visuals", &self.visuals, base)?;
        push_manifest_path(&mut output, "materials", &self.materials, base)?;
        push_manifest_path(&mut output, "textures", &self.textures, base)?;
        if let Some(path) = &self.prefabs {
            push_manifest_path(&mut output, "prefabs", path, base)?;
        }
        if let Some(path) = &self.environment {
            push_manifest_path(&mut output, "environment", path, base)?;
        }
        if let Some(path) = &self.level {
            push_manifest_path(&mut output, "level", path, base)?;
        }
        Ok(output)
    }

    /// Returns the manifests directly declared by this bundle. Runtime asset
    /// files and world includes are available from
    /// [`WorldAssetBundle::dependency_paths`] after validation/loading.
    pub fn declared_paths(&self) -> Vec<&Path> {
        let mut paths = vec![
            self.world.as_path(),
            self.visuals.as_path(),
            self.materials.as_path(),
            self.textures.as_path(),
        ];
        paths.extend(self.prefabs.as_deref());
        paths.extend(self.environment.as_deref());
        paths.extend(self.level.as_deref());
        paths
    }
}

#[derive(Clone)]
pub struct WorldAssetBundle {
    pub paths: WorldAssetBundlePaths,
    pub world: World3D,
    pub visual_manifest: VisualManifest,
    pub visuals: VisualAssetCatalog,
    pub materials: VisualMaterialCatalog,
    pub textures: AssetRegistry,
    pub prefabs: Option<WorldPrefabCatalog>,
    pub environment: WorldEnvironment,
    pub level: Option<WorldLevel>,
    watchers: Vec<FileWatcher>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorldAssetDependencyReport {
    pub changed_files: Vec<PathBuf>,
    pub texture_errors: Vec<String>,
    pub visual_errors: Vec<String>,
    pub material_errors: Vec<String>,
    pub prefab_errors: Vec<String>,
    pub level_errors: Vec<String>,
    pub world_errors: Vec<String>,
    pub environment_errors: Vec<String>,
}

impl WorldAssetDependencyReport {
    pub fn is_ok(&self) -> bool {
        self.error_count() == 0
    }

    pub fn changed(&self) -> bool {
        !self.changed_files.is_empty()
    }

    pub fn error_count(&self) -> usize {
        self.texture_errors.len()
            + self.visual_errors.len()
            + self.material_errors.len()
            + self.prefab_errors.len()
            + self.level_errors.len()
            + self.world_errors.len()
            + self.environment_errors.len()
    }

    pub fn errors(&self) -> Vec<String> {
        let mut errors = Vec::new();
        append_report_errors(&mut errors, "texture", &self.texture_errors);
        append_report_errors(&mut errors, "visual", &self.visual_errors);
        append_report_errors(&mut errors, "material", &self.material_errors);
        append_report_errors(&mut errors, "prefab", &self.prefab_errors);
        append_report_errors(&mut errors, "level", &self.level_errors);
        append_report_errors(&mut errors, "world", &self.world_errors);
        append_report_errors(&mut errors, "environment", &self.environment_errors);
        errors
    }

    pub fn require_ok(&self) -> Result<(), String> {
        if self.is_ok() {
            Ok(())
        } else {
            let mut lines = Vec::new();
            if self.changed() {
                for path in &self.changed_files {
                    lines.push(format!("changed: {}", path.display()));
                }
            }
            lines.extend(self.errors());
            Err(lines.join("\n"))
        }
    }
}

impl WorldAssetBundle {
    pub fn load_manifest(path: impl AsRef<Path>) -> Result<Self, String> {
        Self::load(WorldAssetBundlePaths::load_manifest(path)?)
    }

    pub fn load(paths: WorldAssetBundlePaths) -> Result<Self, String> {
        let loaded = load_bundle_data(&paths)?;
        let watchers = bundle_watchers(&paths)?;
        Ok(Self {
            paths,
            world: loaded.world,
            visual_manifest: loaded.visual_manifest,
            visuals: loaded.visuals,
            materials: loaded.materials,
            textures: loaded.textures,
            prefabs: loaded.prefabs,
            environment: loaded.environment,
            level: loaded.level,
            watchers,
        })
    }

    pub fn reload(&mut self) -> Result<(), String> {
        self.reload_with_report().map(|_| ())
    }

    pub fn reload_with_report(&mut self) -> Result<WorldAssetDependencyReport, String> {
        let report = diagnose_bundle_dependencies(&self.paths, Vec::new());
        report.require_ok()?;
        let loaded = load_bundle_data(&self.paths)?;
        self.world = loaded.world;
        self.visual_manifest = loaded.visual_manifest;
        self.visuals = loaded.visuals;
        self.materials = loaded.materials;
        self.textures = loaded.textures;
        self.prefabs = loaded.prefabs;
        self.environment = loaded.environment;
        self.level = loaded.level;
        self.watchers = bundle_watchers(&self.paths)?;
        Ok(report)
    }

    pub fn reload_if_changed(&mut self) -> Result<bool, String> {
        self.reload_if_changed_with_report()
            .map(|report| report.changed())
    }

    pub fn reload_if_changed_with_report(&mut self) -> Result<WorldAssetDependencyReport, String> {
        let changed_files = check_changed_files(&mut self.watchers)?;
        if changed_files.is_empty() {
            return Ok(WorldAssetDependencyReport::default());
        }
        let report = diagnose_bundle_dependencies(&self.paths, changed_files);
        report.require_ok()?;
        let loaded = load_bundle_data(&self.paths)?;
        self.world = loaded.world;
        self.visual_manifest = loaded.visual_manifest;
        self.visuals = loaded.visuals;
        self.materials = loaded.materials;
        self.textures = loaded.textures;
        self.prefabs = loaded.prefabs;
        self.environment = loaded.environment;
        self.level = loaded.level;
        self.watchers = bundle_watchers(&self.paths)?;
        Ok(report)
    }

    pub fn dependency_report(&self) -> WorldAssetDependencyReport {
        diagnose_bundle_dependencies(&self.paths, Vec::new())
    }

    pub fn dependency_report_for_paths(
        paths: &WorldAssetBundlePaths,
    ) -> WorldAssetDependencyReport {
        diagnose_bundle_dependencies(paths, Vec::new())
    }

    /// Complete validated file closure currently watched by this bundle,
    /// including world includes and texture payloads.
    pub fn dependency_paths(&self) -> Vec<PathBuf> {
        let mut paths = self
            .watchers
            .iter()
            .map(|watcher| watcher.path().to_path_buf())
            .collect::<Vec<_>>();
        paths.sort();
        paths.dedup();
        paths
    }
}

fn required_bundle_field(path: Option<PathBuf>, field: &str) -> Result<PathBuf, String> {
    path.ok_or_else(|| format!("manifest is missing required '{field}' field"))
}

fn safe_bundle_relative_path(value: &str, line: usize) -> Result<PathBuf, String> {
    let path = PathBuf::from(value);
    if value.is_empty() || path.is_absolute() {
        return Err(format!("line {line} path must be non-empty and relative"));
    }
    if path.components().any(|component| {
        matches!(
            component,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    }) {
        return Err(format!(
            "line {line} path cannot escape the manifest directory"
        ));
    }
    Ok(path)
}

fn push_manifest_path(
    output: &mut String,
    field: &str,
    path: &Path,
    base: &Path,
) -> Result<(), String> {
    let relative = path.strip_prefix(base).map_err(|_| {
        format!(
            "bundle {field} path '{}' is outside manifest directory '{}'",
            path.display(),
            base.display()
        )
    })?;
    let relative = relative.to_str().ok_or_else(|| {
        format!(
            "bundle {field} path '{}' is not valid UTF-8",
            relative.display()
        )
    })?;
    safe_bundle_relative_path(relative, 0)?;
    output.push_str(field);
    output.push(' ');
    output.push_str(relative);
    output.push('\n');
    Ok(())
}

struct LoadedWorldBundle {
    world: World3D,
    visual_manifest: VisualManifest,
    visuals: VisualAssetCatalog,
    materials: VisualMaterialCatalog,
    textures: AssetRegistry,
    prefabs: Option<WorldPrefabCatalog>,
    environment: WorldEnvironment,
    level: Option<WorldLevel>,
}

fn load_bundle_data(paths: &WorldAssetBundlePaths) -> Result<LoadedWorldBundle, String> {
    let texture_manifest = AssetManifest::load(path_str(&paths.textures)?)?;
    let texture_base = paths.textures.parent().unwrap_or_else(|| Path::new(""));
    let (textures, texture_diagnostics) =
        AssetRegistry::load_textures_with_base_and_diagnostics(&texture_manifest, texture_base);
    texture_diagnostics.require_ok()?;

    let visual_manifest = VisualManifest::load(path_str(&paths.visuals)?)?;
    let visual_base = paths.visuals.parent().unwrap_or_else(|| Path::new(""));
    let visuals = VisualAssetCatalog::from_manifest(&visual_manifest, visual_base)?;
    let materials = VisualMaterialCatalog::load(path_str(&paths.materials)?)?;
    let texture_ids: Vec<_> = textures.texture_ids().collect();
    validate_visual_catalogs(&visual_manifest, &materials, &texture_ids).require_ok()?;

    let prefabs = paths
        .prefabs
        .as_deref()
        .map(|path| WorldPrefabCatalog::load(path_str(path)?))
        .transpose()?;
    if let Some(prefabs) = &prefabs {
        prefabs.validate(&visuals).require_ok()?;
    }
    let level = paths
        .level
        .as_deref()
        .map(|path| WorldLevel::load(path_str(path)?))
        .transpose()?;
    if let Some(level) = &level {
        level
            .validate_assets(&visuals, &materials, &textures)
            .require_ok()?;
    }
    let mut world = if let Some(prefabs) = &prefabs {
        World3D::load_with_prefabs(path_str(&paths.world)?, prefabs, &visuals)?
    } else {
        World3D::load(path_str(&paths.world)?)?
    };
    if let Some(level) = &level {
        level.add_colliders_to_world_with_visuals(&mut world, &visuals)?;
    }
    world.validate(&visuals).require_ok()?;
    let environment = paths
        .environment
        .as_deref()
        .map(|path| WorldEnvironment::load(path_str(path)?))
        .transpose()?
        .unwrap_or_default();

    Ok(LoadedWorldBundle {
        world,
        visual_manifest,
        visuals,
        materials,
        textures,
        prefabs,
        environment,
        level,
    })
}

fn bundle_watchers(paths: &WorldAssetBundlePaths) -> Result<Vec<FileWatcher>, String> {
    let mut watchers = vec![
        FileWatcher::new(&paths.world)?,
        FileWatcher::new(&paths.visuals)?,
        FileWatcher::new(&paths.materials)?,
        FileWatcher::new(&paths.textures)?,
    ];
    if let Some(prefabs) = &paths.prefabs {
        watchers.push(FileWatcher::new(prefabs)?);
    }
    if let Some(environment) = &paths.environment {
        watchers.push(FileWatcher::new(environment)?);
    }
    if let Some(level) = &paths.level {
        watchers.push(FileWatcher::new(level)?);
    }
    for include in world_include_paths(&paths.world, 0)? {
        watchers.push(FileWatcher::new(include)?);
    }
    let texture_manifest = AssetManifest::load(path_str(&paths.textures)?)?;
    let texture_base = paths.textures.parent().unwrap_or_else(|| Path::new(""));
    for entry in texture_manifest.entries() {
        watchers.push(FileWatcher::new(texture_base.join(&entry.path))?);
    }
    let visual_manifest = VisualManifest::load(path_str(&paths.visuals)?)?;
    let visual_base = paths.visuals.parent().unwrap_or_else(|| Path::new(""));
    for entry in visual_manifest.entries() {
        if let Some(path) = visual_mesh_dependency(&entry.mesh, visual_base) {
            watchers.push(FileWatcher::new(path)?);
        }
    }
    Ok(watchers)
}

fn visual_mesh_dependency(mesh: &str, base: &Path) -> Option<PathBuf> {
    if matches!(
        mesh,
        "cube"
            | "beveled_cube"
            | "beveled_box"
            | "plane"
            | "cone"
            | "tapered_cylinder"
            | "trunk"
            | "post"
            | "upright_quad"
            | "billboard"
            | "crossed_quad"
            | "crossed_billboard"
    ) {
        None
    } else {
        let path = Path::new(mesh);
        Some(if path.is_absolute() {
            path.to_path_buf()
        } else {
            base.join(path)
        })
    }
}

fn check_changed_files(watchers: &mut [FileWatcher]) -> Result<Vec<PathBuf>, String> {
    let mut changed_files = Vec::new();
    for watcher in watchers {
        if watcher.check_changed()? {
            changed_files.push(watcher.path().to_path_buf());
        }
    }
    Ok(changed_files)
}

fn diagnose_bundle_dependencies(
    paths: &WorldAssetBundlePaths,
    changed_files: Vec<PathBuf>,
) -> WorldAssetDependencyReport {
    let mut report = WorldAssetDependencyReport {
        changed_files,
        ..WorldAssetDependencyReport::default()
    };

    let texture_manifest = match AssetManifest::load(path_str_or_display(&paths.textures)) {
        Ok(manifest) => manifest,
        Err(err) => {
            report.texture_errors.push(err);
            AssetManifest::default()
        }
    };
    let texture_base = paths.textures.parent().unwrap_or_else(|| Path::new(""));
    let (textures, texture_diagnostics) =
        AssetRegistry::load_textures_with_base_and_diagnostics(&texture_manifest, texture_base);
    report.texture_errors.extend(texture_diagnostics.errors);

    let visual_manifest = match VisualManifest::load(path_str_or_display(&paths.visuals)) {
        Ok(manifest) => manifest,
        Err(err) => {
            report.visual_errors.push(err);
            VisualManifest::default()
        }
    };
    let visual_base = paths.visuals.parent().unwrap_or_else(|| Path::new(""));
    let visuals = match VisualAssetCatalog::from_manifest(&visual_manifest, visual_base) {
        Ok(visuals) => visuals,
        Err(err) => {
            report.visual_errors.push(err);
            VisualAssetCatalog::default()
        }
    };

    let materials = match VisualMaterialCatalog::load(path_str_or_display(&paths.materials)) {
        Ok(materials) => materials,
        Err(err) => {
            report.material_errors.push(err);
            VisualMaterialCatalog::default()
        }
    };
    let texture_ids: Vec<_> = textures.texture_ids().collect();
    for error in validate_visual_catalogs(&visual_manifest, &materials, &texture_ids).errors {
        if error.starts_with("material ") {
            report.material_errors.push(error);
        } else {
            report.visual_errors.push(error);
        }
    }

    let prefabs = match paths
        .prefabs
        .as_deref()
        .map(|path| WorldPrefabCatalog::load(path_str_or_display(path)))
        .transpose()
    {
        Ok(prefabs) => prefabs,
        Err(err) => {
            report.prefab_errors.push(err);
            None
        }
    };
    if let Some(prefabs) = &prefabs {
        report
            .prefab_errors
            .extend(prefabs.validate(&visuals).errors);
    }

    let level = match paths
        .level
        .as_deref()
        .map(|path| WorldLevel::load(path_str_or_display(path)))
        .transpose()
    {
        Ok(level) => level,
        Err(err) => {
            report.level_errors.push(err);
            None
        }
    };
    if let Some(level) = &level {
        report.level_errors.extend(
            level
                .validate_assets(&visuals, &materials, &textures)
                .errors,
        );
    }

    let world = if let Some(prefabs) = &prefabs {
        World3D::load_with_prefabs(path_str_or_display(&paths.world), prefabs, &visuals)
    } else {
        World3D::load(path_str_or_display(&paths.world))
    };
    match world {
        Ok(mut world) => {
            if let Some(level) = &level {
                if let Err(err) = level.add_colliders_to_world_with_visuals(&mut world, &visuals) {
                    report.level_errors.push(err);
                }
            }
            report.world_errors.extend(world.validate(&visuals).errors);
        }
        Err(err) => report.world_errors.push(err),
    }

    if let Some(environment) = paths.environment.as_deref() {
        if let Err(err) = WorldEnvironment::load(path_str_or_display(environment)) {
            report.environment_errors.push(err);
        }
    }

    report
}

fn append_report_errors(errors: &mut Vec<String>, label: &str, values: &[String]) {
    for value in values {
        errors.push(format!("{label}: {value}"));
    }
}

fn world_include_paths(path: &Path, depth: usize) -> Result<Vec<PathBuf>, String> {
    if depth > 16 {
        return Err(format!(
            "world include depth exceeded while watching '{}'",
            path.display()
        ));
    }
    let text = read_to_string(path).map_err(|err| {
        format!(
            "failed to read world file '{}' for watching: {}",
            path.display(),
            err
        )
    })?;
    let base_dir = path.parent().unwrap_or_else(|| Path::new(""));
    let mut includes = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<_> = line.split_whitespace().collect();
        if let ["include", include_path] = parts.as_slice() {
            let include_path = {
                let include_path = Path::new(include_path);
                if include_path.is_absolute() {
                    include_path.to_path_buf()
                } else {
                    base_dir.join(include_path)
                }
            };
            includes.push(include_path.clone());
            includes.extend(world_include_paths(&include_path, depth + 1)?);
        }
    }
    Ok(includes)
}

fn path_str(path: &Path) -> Result<&str, String> {
    path.to_str()
        .ok_or_else(|| format!("path '{}' is not valid utf-8", path.display()))
}

fn path_str_or_display(path: &Path) -> &str {
    path.to_str().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::fs::{create_dir_all, remove_dir_all, write};
    use std::path::Path;
    use std::thread::sleep;
    use std::time::Duration;

    use super::{WorldAssetBundle, WorldAssetBundlePaths};

    #[test]
    fn bundle_loads_file_backed_world_assets() {
        let (dir, paths) = write_bundle_files("bundle_load", "crate_tex=textures/crate.ppm\n");

        let bundle = WorldAssetBundle::load(paths).unwrap();

        assert_eq!(bundle.world.entities().len(), 1);
        assert!(bundle.visuals.find("crate").is_some());
        assert!(bundle.materials.find("crate").is_some());
        assert_eq!(bundle.textures.len(), 1);
        remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bundle_manifest_round_trips_and_loads_complete_dependency_closure() {
        let (dir, paths) = write_bundle_files("bundle_manifest", "crate_tex=textures/crate.ppm\n");
        create_dir_all(dir.join("meshes")).unwrap();
        write(
            dir.join("meshes/crate.obj"),
            "v -0.5 0.0 -0.5\nv 0.5 0.0 -0.5\nv 0.0 1.0 0.5\nf 1 2 3\n",
        )
        .unwrap();
        write(
            &paths.visuals,
            "crate meshes/crate.obj crate_tex 255 255 255 1 1 1\n",
        )
        .unwrap();
        let manifest = dir.join("main.bundle");
        write(&manifest, paths.to_manifest(&dir).unwrap()).unwrap();

        let loaded_paths = WorldAssetBundlePaths::load_manifest(&manifest).unwrap();
        assert_eq!(loaded_paths, paths);
        let bundle = WorldAssetBundle::load_manifest(&manifest).unwrap();
        let dependencies = bundle.dependency_paths();
        assert!(dependencies.contains(&paths.world));
        assert!(dependencies.contains(&dir.join("textures/crate.ppm")));
        assert!(dependencies.contains(&dir.join("meshes/crate.obj")));
        assert_eq!(
            dependencies
                .iter()
                .filter(|path| **path == paths.world)
                .count(),
            1
        );
        remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bundle_manifest_rejects_escape_duplicate_and_missing_fields() {
        let base = Path::new("/project");
        assert!(
            WorldAssetBundlePaths::parse_manifest(
                "lantern_world_bundle 1\nworld ../outside.world\nvisuals visuals.txt\nmaterials materials.txt\ntextures textures.txt\n",
                base,
            )
            .unwrap_err()
            .contains("cannot escape")
        );
        assert!(
            WorldAssetBundlePaths::parse_manifest(
                "lantern_world_bundle 1\nworld world.txt\nworld other.world\nvisuals visuals.txt\nmaterials materials.txt\ntextures textures.txt\n",
                base,
            )
            .unwrap_err()
            .contains("repeats field 'world'")
        );
        assert!(
            WorldAssetBundlePaths::parse_manifest(
                "lantern_world_bundle 1\nworld world.txt\nvisuals visuals.txt\nmaterials materials.txt\n",
                base,
            )
            .unwrap_err()
            .contains("missing required 'textures'")
        );
    }

    #[test]
    fn bundle_dependency_report_categorizes_asset_errors() {
        let (dir, paths) =
            write_bundle_files("bundle_dependency_report", "crate_tex=textures/crate.ppm\n");
        write(
            &paths.materials,
            "crate missing_tex 255 255 255 0.24 0 0 0 0 0\n",
        )
        .unwrap();
        write(
            &paths.world,
            "entity missing_entity missing_visual 0 0 0 0 0 0 1 1 1\n",
        )
        .unwrap();

        let report = WorldAssetBundle::dependency_report_for_paths(&paths);

        assert!(!report.is_ok());
        assert!(
            report
                .material_errors
                .iter()
                .any(|err| err.contains("missing texture"))
        );
        assert!(
            report
                .world_errors
                .iter()
                .any(|err| err.contains("missing visual"))
        );
        assert!(
            report
                .errors()
                .iter()
                .any(|err| err.starts_with("material:"))
        );
        remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bundle_reload_report_lists_changed_files_on_failure() {
        let (dir, paths) =
            write_bundle_files("bundle_reload_report", "crate_tex=textures/crate.ppm\n");
        let mut bundle = WorldAssetBundle::load(paths.clone()).unwrap();

        sleep(Duration::from_millis(20));
        write(
            &paths.materials,
            "crate missing_tex 255 255 255 0.24 0 0 0 0 0\n",
        )
        .unwrap();
        let err = bundle.reload_if_changed_with_report().unwrap_err();

        assert!(err.contains("changed:"));
        assert!(err.contains("materials.txt"));
        assert!(err.contains("material:"));
        assert!(err.contains("missing texture"));
        remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bundle_reload_keeps_last_valid_assets_on_failure() {
        let (dir, paths) = write_bundle_files("bundle_reload", "crate_tex=textures/crate.ppm\n");
        let mut bundle = WorldAssetBundle::load(paths.clone()).unwrap();

        sleep(Duration::from_millis(20));
        write(
            &paths.materials,
            "crate missing_tex 255 255 255 0.24 0 0 0 0 0\n",
        )
        .unwrap();
        let err = bundle.reload_if_changed().unwrap_err();

        assert!(err.contains("missing texture"));
        assert!(bundle.materials.find("crate").is_some());
        assert!(bundle.textures.texture("crate_tex").is_some());
        remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bundle_reload_detects_included_world_changes() {
        let (dir, paths) =
            write_bundle_files("bundle_include_reload", "crate_tex=textures/crate.ppm\n");
        write(
            dir.join("props.txt"),
            "entity crate crate 0 0 0 0 0 0 1 1 1\n",
        )
        .unwrap();
        write(dir.join("world.txt"), "include props.txt\n").unwrap();
        let mut bundle = WorldAssetBundle::load(paths.clone()).unwrap();

        sleep(Duration::from_millis(20));
        write(
            dir.join("props.txt"),
            "entity crate crate 2 0 0 0 0 0 1 1 1\n",
        )
        .unwrap();
        assert!(bundle.reload_if_changed().unwrap());

        assert_eq!(
            bundle.world.entity("crate").unwrap().transform.position.x,
            2.0
        );
        remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bundle_loads_prefabs_and_environment() {
        let (dir, paths) = write_bundle_files("bundle_prefabs", "crate_tex=textures/crate.ppm\n");
        let prefabs = dir.join("prefabs.txt");
        let environment = dir.join("environment.txt");
        write(
            &prefabs,
            "\
prefab crate_box crate 1 1 1
prefab_tags crate_box prop pickup
prefab_collider crate_box visual
",
        )
        .unwrap();
        write(
            &paths.world,
            "use_prefab crate_box crate 0 0 0 0 0 0 1 1 1\n",
        )
        .unwrap();
        write(
            &environment,
            "\
fog 20 30 40 2 12
light -1 -1 -1 200 210 220 0.8
terrain_albedo 70 90 110
",
        )
        .unwrap();
        let paths = paths.with_prefabs(prefabs).with_environment(environment);

        let bundle = WorldAssetBundle::load(paths).unwrap();

        assert!(bundle.world.entity_has_tag("crate", "pickup"));
        assert!(bundle.world.collider("crate").is_some());
        assert_eq!(
            bundle.environment.terrain_albedo,
            crate::Color::rgb(70, 90, 110)
        );
        remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bundle_reload_detects_prefab_changes() {
        let (dir, paths) =
            write_bundle_files("bundle_prefab_reload", "crate_tex=textures/crate.ppm\n");
        let prefabs = dir.join("prefabs.txt");
        write(
            &prefabs,
            "\
prefab crate_box crate 1 1 1
prefab_tags crate_box prop
",
        )
        .unwrap();
        write(
            &paths.world,
            "use_prefab crate_box crate 0 0 0 0 0 0 1 1 1\n",
        )
        .unwrap();
        let mut bundle = WorldAssetBundle::load(paths.with_prefabs(&prefabs)).unwrap();

        sleep(Duration::from_millis(20));
        write(
            &prefabs,
            "\
prefab crate_box crate 1 1 1
prefab_tags crate_box prop pickup
",
        )
        .unwrap();
        assert!(bundle.reload_if_changed().unwrap());

        assert!(bundle.world.entity_has_tag("crate", "pickup"));
        remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bundle_reload_detects_environment_changes() {
        let (dir, paths) =
            write_bundle_files("bundle_environment", "crate_tex=textures/crate.ppm\n");
        let environment = dir.join("environment.txt");
        write(&environment, "terrain_albedo 70 90 110\n").unwrap();
        let mut bundle = WorldAssetBundle::load(paths.with_environment(&environment)).unwrap();

        sleep(Duration::from_millis(20));
        write(&environment, "terrain_albedo 20 30 40\n").unwrap();
        assert!(bundle.reload_if_changed().unwrap());

        assert_eq!(
            bundle.environment.terrain_albedo,
            crate::Color::rgb(20, 30, 40)
        );
        remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bundle_loads_level_and_merges_static_colliders() {
        let (dir, paths) = write_bundle_files("bundle_level", "crate_tex=textures/crate.ppm\n");
        let level = dir.join("level.txt");
        write(
            &level,
            "\
terrain 0 0 2 2 1 0.1 flat 0
solid_box wall 0 1 -2 4 2 0.25 90 100 110 true
",
        )
        .unwrap();

        let bundle = WorldAssetBundle::load(paths.with_level(&level)).unwrap();

        assert!(
            bundle
                .level
                .as_ref()
                .unwrap()
                .build_terrain_mesh()
                .is_some()
        );
        assert!(bundle.world.collider("wall").is_some());
        remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bundle_reload_detects_level_changes() {
        let (dir, paths) =
            write_bundle_files("bundle_level_reload", "crate_tex=textures/crate.ppm\n");
        let level = dir.join("level.txt");
        write(&level, "terrain 0 0 2 2 1 0.1 flat 0\n").unwrap();
        let mut bundle = WorldAssetBundle::load(paths.with_level(&level)).unwrap();

        sleep(Duration::from_millis(20));
        write(
            &level,
            "\
terrain 0 0 2 2 1 0.1 flat 0
solid_box wall 0 1 -2 4 2 0.25 90 100 110 true
",
        )
        .unwrap();
        assert!(bundle.reload_if_changed().unwrap());

        assert!(bundle.world.collider("wall").is_some());
        remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bundle_reload_keeps_last_valid_level_on_failure() {
        let (dir, paths) = write_bundle_files("bundle_bad_level", "crate_tex=textures/crate.ppm\n");
        let level = dir.join("level.txt");
        write(&level, "solid_box wall 0 1 -2 4 2 0.25 90 100 110 true\n").unwrap();
        let mut bundle = WorldAssetBundle::load(paths.with_level(&level)).unwrap();

        sleep(Duration::from_millis(20));
        write(&level, "solid_box wall 0 1 -2 0 2 0.25 90 100 110 true\n").unwrap();
        let err = bundle.reload_if_changed().unwrap_err();

        assert!(err.contains("non-positive scale"));
        assert!(bundle.world.collider("wall").is_some());
        remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bundle_loads_level_static_visuals_and_merges_colliders() {
        let (dir, paths) = write_bundle_files(
            "bundle_level_static_visuals",
            "crate_tex=textures/crate.ppm\nfloor_tex=textures/floor.ppm\n",
        );
        write(
            dir.join("textures/floor.ppm"),
            "P3\n2 2\n255\n80 100 70 100 120 90\n80 100 70 100 120 90\n",
        )
        .unwrap();
        write(
            &paths.visuals,
            "\
crate cube crate_tex 255 255 255 1 1 1
floor_tile cube floor_tex 255 255 255 1 1 1
",
        )
        .unwrap();
        write(
            &paths.materials,
            "\
crate crate_tex 255 255 255 0.24 0 0 0 0 0
floor_tile floor_tex 255 255 255 0.24 0 0 0 0 0
",
        )
        .unwrap();
        let level = dir.join("level.txt");
        write(
            &level,
            "static_visual floor floor_tile 0 0 0 0 0 0 4 0.2 4 true\n",
        )
        .unwrap();

        let bundle = WorldAssetBundle::load(paths.with_level(&level)).unwrap();

        assert!(bundle.world.collider("floor").is_some());
        assert_eq!(bundle.level.as_ref().unwrap().static_visuals.len(), 1);
        remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bundle_reload_detects_level_static_visual_manifest_changes() {
        let (dir, paths) = write_bundle_files(
            "bundle_level_static_visual_reload",
            "crate_tex=textures/crate.ppm\nfloor_tex=textures/floor.ppm\n",
        );
        write(
            dir.join("textures/floor.ppm"),
            "P3\n2 2\n255\n80 100 70 100 120 90\n80 100 70 100 120 90\n",
        )
        .unwrap();
        write_level_static_visual_assets(&paths, 1.0);
        let level = dir.join("level.txt");
        write(
            &level,
            "static_visual floor floor_tile 0 0 0 0 0 0 4 0.2 4 true\n",
        )
        .unwrap();
        let mut bundle = WorldAssetBundle::load(paths.clone().with_level(&level)).unwrap();

        sleep(Duration::from_millis(20));
        write_level_static_visual_assets(&paths, 2.0);
        assert!(bundle.reload_if_changed().unwrap());

        let collider = bundle.world.collider("floor").unwrap();
        assert_eq!(collider.bounds.min.x, -4.0);
        assert_eq!(collider.bounds.max.x, 4.0);
        remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bundle_reload_keeps_last_valid_static_visual_material_on_failure() {
        let (dir, paths) = write_bundle_files(
            "bundle_bad_level_static_visual_material",
            "crate_tex=textures/crate.ppm\nfloor_tex=textures/floor.ppm\n",
        );
        write(
            dir.join("textures/floor.ppm"),
            "P3\n2 2\n255\n80 100 70 100 120 90\n80 100 70 100 120 90\n",
        )
        .unwrap();
        write_level_static_visual_assets(&paths, 1.0);
        let level = dir.join("level.txt");
        write(
            &level,
            "static_visual floor floor_tile 0 0 0 0 0 0 4 0.2 4 true\n",
        )
        .unwrap();
        let mut bundle = WorldAssetBundle::load(paths.clone().with_level(&level)).unwrap();

        sleep(Duration::from_millis(20));
        write(
            &paths.materials,
            "\
crate crate_tex 255 255 255 0.24 0 0 0 0 0
floor_tile missing_tex 255 255 255 0.24 0 0 0 0 0
",
        )
        .unwrap();
        let err = bundle.reload_if_changed().unwrap_err();

        assert!(err.contains("missing texture"));
        assert!(bundle.world.collider("floor").is_some());
        remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bundle_reload_keeps_last_valid_environment_on_failure() {
        let (dir, paths) =
            write_bundle_files("bundle_bad_environment", "crate_tex=textures/crate.ppm\n");
        let environment = dir.join("environment.txt");
        write(&environment, "terrain_albedo 70 90 110\n").unwrap();
        let mut bundle = WorldAssetBundle::load(paths.with_environment(&environment)).unwrap();

        sleep(Duration::from_millis(20));
        write(&environment, "fog 1 2 3 9 2\n").unwrap();
        let err = bundle.reload_if_changed().unwrap_err();

        assert!(err.contains("fog end"));
        assert_eq!(
            bundle.environment.terrain_albedo,
            crate::Color::rgb(70, 90, 110)
        );
        remove_dir_all(dir).unwrap();
    }

    fn write_bundle_files(
        name: &str,
        texture_manifest: &str,
    ) -> (std::path::PathBuf, WorldAssetBundlePaths) {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-data")
            .join("world-bundles")
            .join(format!(
                "lantern-{name}-{}-{}",
                std::process::id(),
                unique_suffix()
            ));
        let textures = dir.join("textures");
        create_dir_all(&textures).unwrap();
        write(
            textures.join("crate.ppm"),
            "P3\n2 2\n255\n255 0 0 0 255 0\n0 0 255 255 255 0\n",
        )
        .unwrap();
        write(dir.join("textures.txt"), texture_manifest).unwrap();
        write(
            dir.join("visuals.txt"),
            "crate cube crate_tex 255 255 255 1 1 1\n",
        )
        .unwrap();
        write(
            dir.join("materials.txt"),
            "crate crate_tex 255 255 255 0.24 0 0 0 0 0\n",
        )
        .unwrap();
        write(
            dir.join("world.txt"),
            "entity crate crate 0 0 0 0 0 0 1 1 1\n",
        )
        .unwrap();
        let paths = WorldAssetBundlePaths::new(
            dir.join("world.txt"),
            dir.join("visuals.txt"),
            dir.join("materials.txt"),
            dir.join("textures.txt"),
        );
        (dir, paths)
    }

    fn write_level_static_visual_assets(paths: &WorldAssetBundlePaths, floor_visual_scale: f32) {
        write(
            &paths.visuals,
            format!(
                "\
crate cube crate_tex 255 255 255 1 1 1
floor_tile cube floor_tex 255 255 255 {floor_visual_scale} 1 1
"
            ),
        )
        .unwrap();
        write(
            &paths.materials,
            "\
crate crate_tex 255 255 255 0.24 0 0 0 0 0
floor_tile floor_tex 255 255 255 0.24 0 0 0 0 0
",
        )
        .unwrap();
    }

    fn unique_suffix() -> u128 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    }
}
