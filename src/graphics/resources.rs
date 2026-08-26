use std::error::Error;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{Aabb, Color, Mesh, ModelAsset, TextureAsset, TextureFilter};

macro_rules! define_handle {
    ($name:ident, $label:literal) => {
        #[doc = concat!("A stable generational handle to a registered ", $label, ".")]
        #[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
        pub struct $name {
            domain: u64,
            slot: u32,
            generation: u32,
        }

        impl $name {
            /// Identifies the [`GraphicsResources`] registry that issued this
            /// handle. This prevents equal slot generations in separate
            /// registries from aliasing one another.
            pub const fn domain(self) -> u64 {
                self.domain
            }

            /// Returns the stable arena slot used by backend resource caches.
            pub const fn slot(self) -> u32 {
                self.slot
            }

            /// Returns the generation that prevents a removed handle from
            /// resolving after its slot is reused.
            pub const fn generation(self) -> u32 {
                self.generation
            }

            const fn from_raw(domain: u64, raw: RawHandle) -> Self {
                Self {
                    domain,
                    slot: raw.slot,
                    generation: raw.generation,
                }
            }

            const fn raw(self) -> RawHandle {
                RawHandle {
                    slot: self.slot,
                    generation: self.generation,
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(
                    formatter,
                    concat!($label, "[{}:{}:{}]"),
                    self.domain, self.slot, self.generation
                )
            }
        }
    };
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct RawHandle {
    slot: u32,
    generation: u32,
}

define_handle!(MeshHandle, "mesh");
define_handle!(ModelHandle, "model");
define_handle!(TextureHandle, "texture");
define_handle!(MaterialHandle, "material");

/// Monotonically increases when a registered resource is replaced.
///
/// A backend should reuse an uploaded object only while both its handle and
/// revision match. Removing a resource invalidates its generation; replacing
/// one preserves the handle and advances this revision.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct ResourceRevision(u64);

impl ResourceRevision {
    pub(crate) const INVALID: Self = Self(0);

    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Identifies one immutable state of a graphics resource registry.
///
/// Scene packets retain this internally after their full validation pass. Any
/// successful registry mutation advances the epoch, so stale packets fall back
/// to normal per-resource revision validation while unchanged packets can be
/// accepted in constant time.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(crate) struct GraphicsResourceStamp {
    domain: u64,
    mutation_epoch: u64,
}

/// An owned, backend-neutral surface material.
///
/// Lighting and fog are scene state rather than material state; see
/// [`crate::graphics::SceneEnvironment`]. Texture references use stable
/// [`TextureHandle`]s instead of borrowing CPU pixels, so packets can be queued
/// without tying them to a `TextureAsset` lifetime.
///
/// `albedo`, `emissive`, the base-color `texture`, and `emissive_texture` are
/// authored in sRGB space. The native renderer decodes them before lighting.
/// `normal_texture` and `orm_texture` are linear data textures. ORM channels are
/// occlusion in red, roughness in green, and metallic in blue. Scalar material
/// values multiply their corresponding texture channels.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphicsMaterial {
    /// sRGB base-color factor.
    pub albedo: Color,
    /// Optional sRGB base-color texture. Kept under its original field name so
    /// existing callers remain source-compatible when using struct update
    /// syntax.
    pub texture: Option<TextureHandle>,
    /// Optional tangent-space normal map stored as linear RGB data.
    pub normal_texture: Option<TextureHandle>,
    /// Optional linear occlusion/roughness/metallic texture (R/G/B).
    pub orm_texture: Option<TextureHandle>,
    /// Optional sRGB emissive texture.
    pub emissive_texture: Option<TextureHandle>,
    /// Sampling filter shared by every populated material texture slot.
    pub texture_filter: TextureFilter,
    /// Per-material UV tiling applied by native backends before sampling all
    /// populated texture slots. Values must be finite and greater than zero.
    pub uv_scale: crate::Vec2,
    pub ambient: f32,
    /// sRGB emissive factor.
    pub emissive: Color,
    pub emissive_intensity: f32,
    pub alpha_cutoff: f32,
    pub opacity: f32,
    /// Dielectric reflection strength. Native PBR maps this to a 0..0.04 F0.
    pub specular: f32,
    /// Perceptual roughness factor, multiplied by ORM green when present.
    pub roughness: f32,
    /// Metallic factor, multiplied by ORM blue when present.
    pub metallic: f32,
    /// Tangent-space X/Y strength for the optional normal map.
    pub normal_scale: f32,
    /// Blend strength for the optional ORM red occlusion channel.
    pub occlusion_strength: f32,
}

impl GraphicsMaterial {
    pub(crate) fn texture_handles(&self) -> [Option<TextureHandle>; 4] {
        [
            self.texture,
            self.normal_texture,
            self.orm_texture,
            self.emissive_texture,
        ]
    }
}

impl Default for GraphicsMaterial {
    fn default() -> Self {
        Self {
            albedo: Color::WHITE,
            texture: None,
            normal_texture: None,
            orm_texture: None,
            emissive_texture: None,
            texture_filter: TextureFilter::Linear,
            uv_scale: crate::Vec2::new(1.0, 1.0),
            ambient: 0.24,
            emissive: Color::BLACK,
            emissive_intensity: 0.0,
            alpha_cutoff: 0.0,
            opacity: 1.0,
            specular: 0.0,
            roughness: 0.75,
            metallic: 0.0,
            normal_scale: 1.0,
            occlusion_strength: 1.0,
        }
    }
}

/// Reports malformed resources, stale handles, and invalid dependencies.
#[derive(Clone, Debug, PartialEq)]
pub enum GraphicsResourceError {
    MeshIndexCount {
        index_count: usize,
    },
    MeshIndexOutOfBounds {
        index_offset: usize,
        index: usize,
        vertex_count: usize,
    },
    MeshTooLarge {
        vertex_count: usize,
    },
    MeshIndexCountTooLarge {
        index_count: usize,
    },
    NonFiniteMeshVertex {
        vertex: usize,
        attribute: &'static str,
    },
    InvalidModel(String),
    EmptyTexture,
    TextureTooLarge {
        width: usize,
        height: usize,
    },
    TextureDimensionsOverflow {
        width: usize,
        height: usize,
    },
    TexturePixelCount {
        expected: usize,
        actual: usize,
    },
    TextureAlphaCount {
        expected: usize,
        actual: usize,
    },
    NonFiniteMaterialField {
        field: &'static str,
    },
    MaterialFieldOutOfRange {
        field: &'static str,
        min: f32,
        max: Option<f32>,
        value: f32,
    },
    MissingMaterialTexture {
        texture: TextureHandle,
    },
    InvalidMeshHandle(MeshHandle),
    InvalidModelHandle(ModelHandle),
    InvalidTextureHandle(TextureHandle),
    InvalidMaterialHandle(MaterialHandle),
    TextureInUse {
        texture: TextureHandle,
        material: MaterialHandle,
    },
    RevisionExhausted {
        resource: &'static str,
        slot: u32,
    },
    CapacityExceeded,
}

impl fmt::Display for GraphicsResourceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MeshIndexCount { index_count } => write!(
                formatter,
                "mesh index count {index_count} is not divisible by three"
            ),
            Self::MeshIndexOutOfBounds {
                index_offset,
                index,
                vertex_count,
            } => write!(
                formatter,
                "mesh index {index} at offset {index_offset} exceeds {vertex_count} vertices"
            ),
            Self::MeshTooLarge { vertex_count } => write!(
                formatter,
                "mesh has {vertex_count} vertices; backend-neutral indices are limited to u32"
            ),
            Self::MeshIndexCountTooLarge { index_count } => write!(
                formatter,
                "mesh has {index_count} indices; a backend-neutral draw is limited to u32"
            ),
            Self::NonFiniteMeshVertex { vertex, attribute } => {
                write!(formatter, "mesh vertex {vertex} has non-finite {attribute}")
            }
            Self::InvalidModel(reason) => write!(formatter, "invalid model: {reason}"),
            Self::EmptyTexture => write!(formatter, "texture dimensions must be non-zero"),
            Self::TextureTooLarge { width, height } => write!(
                formatter,
                "texture {width}x{height} exceeds backend-neutral u32 dimensions"
            ),
            Self::TextureDimensionsOverflow { width, height } => {
                write!(formatter, "texture dimensions {width}x{height} overflow")
            }
            Self::TexturePixelCount { expected, actual } => write!(
                formatter,
                "texture has {actual} pixels but its dimensions require {expected}"
            ),
            Self::TextureAlphaCount { expected, actual } => write!(
                formatter,
                "texture has {actual} alpha samples but its dimensions require {expected}"
            ),
            Self::NonFiniteMaterialField { field } => {
                write!(formatter, "material field '{field}' is not finite")
            }
            Self::MaterialFieldOutOfRange {
                field,
                min,
                max,
                value,
            } => {
                if let Some(max) = max {
                    write!(
                        formatter,
                        "material field '{field}' value {value} is outside {min}..={max}"
                    )
                } else {
                    write!(
                        formatter,
                        "material field '{field}' value {value} is below {min}"
                    )
                }
            }
            Self::MissingMaterialTexture { texture } => {
                write!(formatter, "material references missing {texture}")
            }
            Self::InvalidMeshHandle(handle) => write!(formatter, "invalid {handle}"),
            Self::InvalidModelHandle(handle) => write!(formatter, "invalid {handle}"),
            Self::InvalidTextureHandle(handle) => write!(formatter, "invalid {handle}"),
            Self::InvalidMaterialHandle(handle) => write!(formatter, "invalid {handle}"),
            Self::TextureInUse { texture, material } => {
                write!(
                    formatter,
                    "cannot remove {texture}; it is used by {material}"
                )
            }
            Self::RevisionExhausted { resource, slot } => write!(
                formatter,
                "{resource} resource revision exhausted at slot {slot}"
            ),
            Self::CapacityExceeded => write!(formatter, "graphics resource capacity exceeded"),
        }
    }
}

impl Error for GraphicsResourceError {}

struct Slot<T> {
    generation: u32,
    revision: ResourceRevision,
    value: Option<T>,
}

struct Arena<T> {
    slots: Vec<Slot<T>>,
    free: Vec<u32>,
    len: usize,
}

impl<T> Default for Arena<T> {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
            len: 0,
        }
    }
}

impl<T> Arena<T> {
    fn insert(&mut self, value: T) -> Result<RawHandle, GraphicsResourceError> {
        while let Some(slot_index) = self.free.pop() {
            let slot = &mut self.slots[slot_index as usize];
            if slot.generation == u32::MAX || slot.value.is_some() {
                continue;
            }
            slot.value = Some(value);
            slot.revision = ResourceRevision(1);
            self.len += 1;
            return Ok(RawHandle {
                slot: slot_index,
                generation: slot.generation,
            });
        }

        let slot_index =
            u32::try_from(self.slots.len()).map_err(|_| GraphicsResourceError::CapacityExceeded)?;
        self.slots.push(Slot {
            generation: 1,
            revision: ResourceRevision(1),
            value: Some(value),
        });
        self.len += 1;
        Ok(RawHandle {
            slot: slot_index,
            generation: 1,
        })
    }

    fn get(&self, handle: RawHandle) -> Option<&T> {
        let slot = self.slots.get(handle.slot as usize)?;
        (slot.generation == handle.generation)
            .then_some(slot.value.as_ref())
            .flatten()
    }

    fn revision(&self, handle: RawHandle) -> Option<ResourceRevision> {
        let slot = self.slots.get(handle.slot as usize)?;
        (slot.generation == handle.generation && slot.value.is_some()).then_some(slot.revision)
    }

    fn replace(&mut self, handle: RawHandle, value: T) -> Result<T, ArenaReplaceError> {
        let slot = self
            .slots
            .get_mut(handle.slot as usize)
            .ok_or(ArenaReplaceError::InvalidHandle)?;
        if slot.generation != handle.generation {
            return Err(ArenaReplaceError::InvalidHandle);
        }
        let next_revision = slot
            .revision
            .0
            .checked_add(1)
            .ok_or(ArenaReplaceError::RevisionExhausted)?;
        let existing = slot
            .value
            .as_mut()
            .ok_or(ArenaReplaceError::InvalidHandle)?;
        let old = std::mem::replace(existing, value);
        slot.revision = ResourceRevision(next_revision);
        Ok(old)
    }

    fn remove(&mut self, handle: RawHandle) -> Option<T> {
        let slot = self.slots.get_mut(handle.slot as usize)?;
        if slot.generation != handle.generation {
            return None;
        }
        let value = slot.value.take()?;
        self.len -= 1;
        if let Some(next_generation) = slot.generation.checked_add(1) {
            slot.generation = next_generation;
            self.free.push(handle.slot);
        }
        Some(value)
    }

    fn len(&self) -> usize {
        self.len
    }

    fn iter(&self) -> impl Iterator<Item = (RawHandle, ResourceRevision, &T)> {
        self.slots.iter().enumerate().filter_map(|(index, slot)| {
            Some((
                RawHandle {
                    slot: u32::try_from(index).ok()?,
                    generation: slot.generation,
                },
                slot.revision,
                slot.value.as_ref()?,
            ))
        })
    }
}

enum ArenaReplaceError {
    InvalidHandle,
    RevisionExhausted,
}

/// Owns immutable CPU resources shared by software and hardware renderers.
///
/// Resource access is read-only. Use the `replace_*` methods to hot-reload an
/// asset while preserving its handle and advancing its revision. Removal
/// invalidates the handle generation, including when its arena slot is reused.
pub struct GraphicsResources {
    domain: u64,
    mutation_epoch: u64,
    meshes: Arena<Mesh>,
    mesh_bounds: Vec<Option<MeshBoundsEntry>>,
    models: Arena<ModelAsset>,
    textures: Arena<TextureAsset>,
    materials: Arena<GraphicsMaterial>,
}

#[derive(Clone, Copy, Debug)]
struct MeshBoundsEntry {
    generation: u32,
    bounds: Aabb,
}

impl Default for GraphicsResources {
    fn default() -> Self {
        static NEXT_DOMAIN: AtomicU64 = AtomicU64::new(1);
        let domain = NEXT_DOMAIN.fetch_add(1, Ordering::Relaxed);
        assert_ne!(domain, 0, "graphics resource registry domain exhausted");
        Self {
            domain,
            mutation_epoch: 0,
            meshes: Arena::default(),
            mesh_bounds: Vec::new(),
            models: Arena::default(),
            textures: Arena::default(),
            materials: Arena::default(),
        }
    }
}

impl GraphicsResources {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the process-local identity embedded in handles from this
    /// registry. Backends may include it in cache partitioning diagnostics.
    pub const fn domain(&self) -> u64 {
        self.domain
    }

    pub(crate) const fn validation_stamp(&self) -> GraphicsResourceStamp {
        GraphicsResourceStamp {
            domain: self.domain,
            mutation_epoch: self.mutation_epoch,
        }
    }

    pub fn insert_mesh(&mut self, mesh: Mesh) -> Result<MeshHandle, GraphicsResourceError> {
        validate_mesh(&mesh)?;
        let bounds = mesh.bounds();
        let raw = self.meshes.insert(mesh)?;
        let handle = MeshHandle::from_raw(self.domain, raw);
        let slot = handle.slot() as usize;
        if self.mesh_bounds.len() <= slot {
            self.mesh_bounds.resize(slot + 1, None);
        }
        debug_assert!(self.mesh_bounds[slot].is_none());
        self.mesh_bounds[slot] = Some(MeshBoundsEntry {
            generation: handle.generation(),
            bounds,
        });
        self.advance_mutation_epoch();
        Ok(handle)
    }

    pub fn mesh(&self, handle: MeshHandle) -> Option<&Mesh> {
        self.owns_mesh(handle)
            .then(|| self.meshes.get(handle.raw()))
            .flatten()
    }

    pub fn mesh_revision(&self, handle: MeshHandle) -> Option<ResourceRevision> {
        self.owns_mesh(handle)
            .then(|| self.meshes.revision(handle.raw()))
            .flatten()
    }

    /// Returns the bounds computed when this mesh was inserted or replaced.
    ///
    /// Keeping this alongside the registered mesh lets per-frame scene
    /// encoders cull repeated instances without rescanning immutable vertex
    /// positions. The generational handle prevents a removed mesh's bounds
    /// from being observed after its arena slot is reused.
    pub(super) fn mesh_bounds(&self, handle: MeshHandle) -> Option<Aabb> {
        if !self.owns_mesh(handle) {
            return None;
        }
        self.mesh_bounds
            .get(handle.slot() as usize)
            .and_then(Option::as_ref)
            .filter(|entry| entry.generation == handle.generation())
            .map(|entry| entry.bounds)
    }

    pub fn replace_mesh(
        &mut self,
        handle: MeshHandle,
        mesh: Mesh,
    ) -> Result<Mesh, GraphicsResourceError> {
        validate_mesh(&mesh)?;
        if !self.owns_mesh(handle) {
            return Err(GraphicsResourceError::InvalidMeshHandle(handle));
        }
        let bounds = mesh.bounds();
        let previous = self.meshes.replace(handle.raw(), mesh).map_err(|err| {
            map_replace_error(err, "mesh", handle.slot, || {
                GraphicsResourceError::InvalidMeshHandle(handle)
            })
        })?;
        let cached = self
            .mesh_bounds
            .get_mut(handle.slot() as usize)
            .and_then(Option::as_mut)
            .expect("a resident mesh must retain its cached bounds slot");
        debug_assert_eq!(cached.generation, handle.generation());
        cached.bounds = bounds;
        self.advance_mutation_epoch();
        Ok(previous)
    }

    pub fn remove_mesh(&mut self, handle: MeshHandle) -> Result<Mesh, GraphicsResourceError> {
        if !self.owns_mesh(handle) {
            return Err(GraphicsResourceError::InvalidMeshHandle(handle));
        }
        let removed = self
            .meshes
            .remove(handle.raw())
            .ok_or(GraphicsResourceError::InvalidMeshHandle(handle))?;
        let bounds = self
            .mesh_bounds
            .get_mut(handle.slot() as usize)
            .and_then(Option::take);
        debug_assert_eq!(
            bounds.map(|entry| entry.generation),
            Some(handle.generation())
        );
        self.advance_mutation_epoch();
        Ok(removed)
    }

    pub fn meshes(&self) -> impl Iterator<Item = (MeshHandle, ResourceRevision, &Mesh)> + '_ {
        self.meshes.iter().map(|(handle, revision, mesh)| {
            (MeshHandle::from_raw(self.domain, handle), revision, mesh)
        })
    }

    pub fn mesh_count(&self) -> usize {
        self.meshes.len()
    }

    /// Registers a validated renderer-neutral model for persistent backend use.
    pub fn insert_model(
        &mut self,
        model: ModelAsset,
    ) -> Result<ModelHandle, GraphicsResourceError> {
        model
            .require_valid()
            .map_err(GraphicsResourceError::InvalidModel)?;
        let handle = self
            .models
            .insert(model)
            .map(|handle| ModelHandle::from_raw(self.domain, handle))?;
        self.advance_mutation_epoch();
        Ok(handle)
    }

    pub fn model(&self, handle: ModelHandle) -> Option<&ModelAsset> {
        self.owns_model(handle)
            .then(|| self.models.get(handle.raw()))
            .flatten()
    }

    pub fn model_revision(&self, handle: ModelHandle) -> Option<ResourceRevision> {
        self.owns_model(handle)
            .then(|| self.models.revision(handle.raw()))
            .flatten()
    }

    pub fn replace_model(
        &mut self,
        handle: ModelHandle,
        model: ModelAsset,
    ) -> Result<ModelAsset, GraphicsResourceError> {
        model
            .require_valid()
            .map_err(GraphicsResourceError::InvalidModel)?;
        if !self.owns_model(handle) {
            return Err(GraphicsResourceError::InvalidModelHandle(handle));
        }
        let previous = self.models.replace(handle.raw(), model).map_err(|err| {
            map_replace_error(err, "model", handle.slot, || {
                GraphicsResourceError::InvalidModelHandle(handle)
            })
        })?;
        self.advance_mutation_epoch();
        Ok(previous)
    }

    pub fn remove_model(
        &mut self,
        handle: ModelHandle,
    ) -> Result<ModelAsset, GraphicsResourceError> {
        if !self.owns_model(handle) {
            return Err(GraphicsResourceError::InvalidModelHandle(handle));
        }
        let removed = self
            .models
            .remove(handle.raw())
            .ok_or(GraphicsResourceError::InvalidModelHandle(handle))?;
        self.advance_mutation_epoch();
        Ok(removed)
    }

    pub fn models(
        &self,
    ) -> impl Iterator<Item = (ModelHandle, ResourceRevision, &ModelAsset)> + '_ {
        self.models.iter().map(|(handle, revision, model)| {
            (ModelHandle::from_raw(self.domain, handle), revision, model)
        })
    }

    pub fn model_count(&self) -> usize {
        self.models.len()
    }

    pub fn insert_texture(
        &mut self,
        texture: TextureAsset,
    ) -> Result<TextureHandle, GraphicsResourceError> {
        validate_texture(&texture)?;
        let handle = self
            .textures
            .insert(texture)
            .map(|handle| TextureHandle::from_raw(self.domain, handle))?;
        self.advance_mutation_epoch();
        Ok(handle)
    }

    pub fn texture(&self, handle: TextureHandle) -> Option<&TextureAsset> {
        self.owns_texture(handle)
            .then(|| self.textures.get(handle.raw()))
            .flatten()
    }

    pub fn texture_revision(&self, handle: TextureHandle) -> Option<ResourceRevision> {
        self.owns_texture(handle)
            .then(|| self.textures.revision(handle.raw()))
            .flatten()
    }

    pub fn replace_texture(
        &mut self,
        handle: TextureHandle,
        texture: TextureAsset,
    ) -> Result<TextureAsset, GraphicsResourceError> {
        validate_texture(&texture)?;
        if !self.owns_texture(handle) {
            return Err(GraphicsResourceError::InvalidTextureHandle(handle));
        }
        let previous = self
            .textures
            .replace(handle.raw(), texture)
            .map_err(|err| {
                map_replace_error(err, "texture", handle.slot, || {
                    GraphicsResourceError::InvalidTextureHandle(handle)
                })
            })?;
        self.advance_mutation_epoch();
        Ok(previous)
    }

    pub fn remove_texture(
        &mut self,
        handle: TextureHandle,
    ) -> Result<TextureAsset, GraphicsResourceError> {
        if self.texture(handle).is_none() {
            return Err(GraphicsResourceError::InvalidTextureHandle(handle));
        }
        if let Some((material, _, _)) = self
            .materials()
            .find(|(_, _, material)| material.texture_handles().contains(&Some(handle)))
        {
            return Err(GraphicsResourceError::TextureInUse {
                texture: handle,
                material,
            });
        }
        let removed = self
            .textures
            .remove(handle.raw())
            .ok_or(GraphicsResourceError::InvalidTextureHandle(handle))?;
        self.advance_mutation_epoch();
        Ok(removed)
    }

    pub fn textures(
        &self,
    ) -> impl Iterator<Item = (TextureHandle, ResourceRevision, &TextureAsset)> + '_ {
        self.textures.iter().map(|(handle, revision, texture)| {
            (
                TextureHandle::from_raw(self.domain, handle),
                revision,
                texture,
            )
        })
    }

    pub fn texture_count(&self) -> usize {
        self.textures.len()
    }

    pub fn insert_material(
        &mut self,
        material: GraphicsMaterial,
    ) -> Result<MaterialHandle, GraphicsResourceError> {
        self.validate_material(&material)?;
        let handle = self
            .materials
            .insert(material)
            .map(|handle| MaterialHandle::from_raw(self.domain, handle))?;
        self.advance_mutation_epoch();
        Ok(handle)
    }

    pub fn material(&self, handle: MaterialHandle) -> Option<&GraphicsMaterial> {
        self.owns_material(handle)
            .then(|| self.materials.get(handle.raw()))
            .flatten()
    }

    pub fn material_revision(&self, handle: MaterialHandle) -> Option<ResourceRevision> {
        self.owns_material(handle)
            .then(|| self.materials.revision(handle.raw()))
            .flatten()
    }

    pub fn replace_material(
        &mut self,
        handle: MaterialHandle,
        material: GraphicsMaterial,
    ) -> Result<GraphicsMaterial, GraphicsResourceError> {
        self.validate_material(&material)?;
        if !self.owns_material(handle) {
            return Err(GraphicsResourceError::InvalidMaterialHandle(handle));
        }
        let previous = self
            .materials
            .replace(handle.raw(), material)
            .map_err(|err| {
                map_replace_error(err, "material", handle.slot, || {
                    GraphicsResourceError::InvalidMaterialHandle(handle)
                })
            })?;
        self.advance_mutation_epoch();
        Ok(previous)
    }

    pub fn remove_material(
        &mut self,
        handle: MaterialHandle,
    ) -> Result<GraphicsMaterial, GraphicsResourceError> {
        if !self.owns_material(handle) {
            return Err(GraphicsResourceError::InvalidMaterialHandle(handle));
        }
        let removed = self
            .materials
            .remove(handle.raw())
            .ok_or(GraphicsResourceError::InvalidMaterialHandle(handle))?;
        self.advance_mutation_epoch();
        Ok(removed)
    }

    pub fn materials(
        &self,
    ) -> impl Iterator<Item = (MaterialHandle, ResourceRevision, &GraphicsMaterial)> + '_ {
        self.materials.iter().map(|(handle, revision, material)| {
            (
                MaterialHandle::from_raw(self.domain, handle),
                revision,
                material,
            )
        })
    }

    pub fn material_count(&self) -> usize {
        self.materials.len()
    }

    fn validate_material(&self, material: &GraphicsMaterial) -> Result<(), GraphicsResourceError> {
        validate_material_fields(material)?;
        for texture in material.texture_handles().into_iter().flatten() {
            if self.texture(texture).is_none() {
                return Err(GraphicsResourceError::MissingMaterialTexture { texture });
            }
        }
        Ok(())
    }

    fn owns_mesh(&self, handle: MeshHandle) -> bool {
        handle.domain == self.domain
    }

    fn owns_model(&self, handle: ModelHandle) -> bool {
        handle.domain == self.domain
    }

    fn owns_texture(&self, handle: TextureHandle) -> bool {
        handle.domain == self.domain
    }

    fn owns_material(&self, handle: MaterialHandle) -> bool {
        handle.domain == self.domain
    }

    fn advance_mutation_epoch(&mut self) {
        self.mutation_epoch = self
            .mutation_epoch
            .checked_add(1)
            .expect("graphics resource mutation epoch exhausted");
    }
}

fn map_replace_error(
    error: ArenaReplaceError,
    resource: &'static str,
    slot: u32,
    invalid: impl FnOnce() -> GraphicsResourceError,
) -> GraphicsResourceError {
    match error {
        ArenaReplaceError::InvalidHandle => invalid(),
        ArenaReplaceError::RevisionExhausted => {
            GraphicsResourceError::RevisionExhausted { resource, slot }
        }
    }
}

fn validate_mesh(mesh: &Mesh) -> Result<(), GraphicsResourceError> {
    if !mesh.indices().len().is_multiple_of(3) {
        return Err(GraphicsResourceError::MeshIndexCount {
            index_count: mesh.indices().len(),
        });
    }
    if mesh.vertices().len() > u32::MAX as usize {
        return Err(GraphicsResourceError::MeshTooLarge {
            vertex_count: mesh.vertices().len(),
        });
    }
    if mesh.indices().len() > u32::MAX as usize {
        return Err(GraphicsResourceError::MeshIndexCountTooLarge {
            index_count: mesh.indices().len(),
        });
    }
    for (vertex_index, vertex) in mesh.vertices().iter().enumerate() {
        if !vec3_finite(vertex.pos) {
            return Err(GraphicsResourceError::NonFiniteMeshVertex {
                vertex: vertex_index,
                attribute: "position",
            });
        }
        if !vec3_finite(vertex.normal) {
            return Err(GraphicsResourceError::NonFiniteMeshVertex {
                vertex: vertex_index,
                attribute: "normal",
            });
        }
        if !vertex.uv.x.is_finite() || !vertex.uv.y.is_finite() {
            return Err(GraphicsResourceError::NonFiniteMeshVertex {
                vertex: vertex_index,
                attribute: "texture coordinates",
            });
        }
    }
    for (offset, index) in mesh.indices().iter().copied().enumerate() {
        if index >= mesh.vertices().len() {
            return Err(GraphicsResourceError::MeshIndexOutOfBounds {
                index_offset: offset,
                index,
                vertex_count: mesh.vertices().len(),
            });
        }
    }
    Ok(())
}

fn validate_texture(texture: &TextureAsset) -> Result<(), GraphicsResourceError> {
    if texture.width == 0 || texture.height == 0 {
        return Err(GraphicsResourceError::EmptyTexture);
    }
    if texture.width > u32::MAX as usize || texture.height > u32::MAX as usize {
        return Err(GraphicsResourceError::TextureTooLarge {
            width: texture.width,
            height: texture.height,
        });
    }
    let expected = texture.width.checked_mul(texture.height).ok_or(
        GraphicsResourceError::TextureDimensionsOverflow {
            width: texture.width,
            height: texture.height,
        },
    )?;
    if texture.pixels.len() != expected {
        return Err(GraphicsResourceError::TexturePixelCount {
            expected,
            actual: texture.pixels.len(),
        });
    }
    if !texture.alpha.is_empty() && texture.alpha.len() != expected {
        return Err(GraphicsResourceError::TextureAlphaCount {
            expected,
            actual: texture.alpha.len(),
        });
    }
    Ok(())
}

fn validate_material_fields(material: &GraphicsMaterial) -> Result<(), GraphicsResourceError> {
    validate_material_min("uv_scale.x", material.uv_scale.x, f32::MIN_POSITIVE)?;
    validate_material_min("uv_scale.y", material.uv_scale.y, f32::MIN_POSITIVE)?;
    validate_material_min("ambient", material.ambient, 0.0)?;
    validate_material_min("emissive_intensity", material.emissive_intensity, 0.0)?;
    validate_material_range("alpha_cutoff", material.alpha_cutoff, 0.0, 1.0)?;
    validate_material_range("opacity", material.opacity, 0.0, 1.0)?;
    validate_material_range("specular", material.specular, 0.0, 1.0)?;
    validate_material_range("roughness", material.roughness, 0.0, 1.0)?;
    validate_material_range("metallic", material.metallic, 0.0, 1.0)?;
    validate_material_min("normal_scale", material.normal_scale, 0.0)?;
    validate_material_range("occlusion_strength", material.occlusion_strength, 0.0, 1.0)
}

fn validate_material_min(
    field: &'static str,
    value: f32,
    min: f32,
) -> Result<(), GraphicsResourceError> {
    if !value.is_finite() {
        return Err(GraphicsResourceError::NonFiniteMaterialField { field });
    }
    if value < min {
        return Err(GraphicsResourceError::MaterialFieldOutOfRange {
            field,
            min,
            max: None,
            value,
        });
    }
    Ok(())
}

fn validate_material_range(
    field: &'static str,
    value: f32,
    min: f32,
    max: f32,
) -> Result<(), GraphicsResourceError> {
    if !value.is_finite() {
        return Err(GraphicsResourceError::NonFiniteMaterialField { field });
    }
    if !(min..=max).contains(&value) {
        return Err(GraphicsResourceError::MaterialFieldOutOfRange {
            field,
            min,
            max: Some(max),
            value,
        });
    }
    Ok(())
}

fn vec3_finite(vector: crate::Vec3) -> bool {
    vector.x.is_finite() && vector.y.is_finite() && vector.z.is_finite()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Mesh, ModelMeshAsset, ModelNodeAsset, ModelPrimitiveAsset, ModelVertex, Vec2, Vec3,
    };

    fn simple_model(scale: f32) -> ModelAsset {
        ModelAsset {
            nodes: vec![ModelNodeAsset {
                mesh: Some(0),
                ..ModelNodeAsset::default()
            }],
            meshes: vec![ModelMeshAsset {
                primitives: vec![ModelPrimitiveAsset {
                    vertices: vec![
                        ModelVertex::new(Vec3::ZERO, Vec3::Z, Vec2::new(0.0, 0.0)),
                        ModelVertex::new(Vec3::new(scale, 0.0, 0.0), Vec3::Z, Vec2::new(1.0, 0.0)),
                        ModelVertex::new(Vec3::new(0.0, scale, 0.0), Vec3::Z, Vec2::new(0.0, 1.0)),
                    ],
                    indices: vec![0, 1, 2],
                    ..ModelPrimitiveAsset::default()
                }],
                ..ModelMeshAsset::default()
            }],
            ..ModelAsset::default()
        }
    }

    #[test]
    fn validation_stamp_advances_only_after_successful_mutation() {
        let mut resources = GraphicsResources::new();
        let initial = resources.validation_stamp();

        assert!(
            resources
                .insert_mesh(Mesh::new(Vec::new(), vec![0]))
                .is_err()
        );
        assert_eq!(resources.validation_stamp(), initial);

        let mesh = resources
            .insert_mesh(Mesh::cube(1.0, Color::WHITE))
            .unwrap();
        let inserted = resources.validation_stamp();
        assert_ne!(inserted, initial);

        resources
            .replace_mesh(mesh, Mesh::cube(2.0, Color::WHITE))
            .unwrap();
        let replaced = resources.validation_stamp();
        assert_ne!(replaced, inserted);

        resources.remove_mesh(mesh).unwrap();
        assert_ne!(resources.validation_stamp(), replaced);
    }

    #[test]
    fn removed_handles_never_alias_reused_slots() {
        let mut resources = GraphicsResources::new();
        let first = resources
            .insert_mesh(Mesh::cube(1.0, Color::WHITE))
            .unwrap();
        resources.remove_mesh(first).unwrap();
        let second = resources
            .insert_mesh(Mesh::cube(2.0, Color::WHITE))
            .unwrap();

        assert_eq!(first.slot(), second.slot());
        assert_ne!(first.generation(), second.generation());
        assert!(resources.mesh(first).is_none());
        assert!(resources.mesh(second).is_some());
    }

    #[test]
    fn mesh_bounds_follow_insert_replace_remove_and_slot_reuse() {
        let mut resources = GraphicsResources::new();
        let first_mesh = Mesh::cube(1.0, Color::WHITE);
        let first_expected = first_mesh.bounds();
        let first = resources.insert_mesh(first_mesh).unwrap();
        assert_eq!(resources.mesh_bounds(first), Some(first_expected));

        let replacement = Mesh::cube(3.0, Color::BLACK);
        let replacement_expected = replacement.bounds();
        resources.replace_mesh(first, replacement).unwrap();
        assert_eq!(resources.mesh_bounds(first), Some(replacement_expected));

        resources.remove_mesh(first).unwrap();
        assert_eq!(resources.mesh_bounds(first), None);

        let reused_mesh = Mesh::plane(5.0, Color::WHITE);
        let reused_expected = reused_mesh.bounds();
        let reused = resources.insert_mesh(reused_mesh).unwrap();
        assert_eq!(first.slot(), reused.slot());
        assert_ne!(first.generation(), reused.generation());
        assert_eq!(resources.mesh_bounds(first), None);
        assert_eq!(resources.mesh_bounds(reused), Some(reused_expected));
    }

    #[test]
    fn replacement_preserves_handle_and_advances_revision() {
        let mut resources = GraphicsResources::new();
        let handle = resources
            .insert_texture(TextureAsset::solid(2, 2, Color::WHITE))
            .unwrap();
        let before = resources.texture_revision(handle).unwrap();

        resources
            .replace_texture(handle, TextureAsset::solid(4, 4, Color::BLACK))
            .unwrap();

        assert_eq!(resources.texture(handle).unwrap().width, 4);
        assert!(resources.texture_revision(handle).unwrap() > before);
    }

    #[test]
    fn models_are_validated_and_revisioned_like_other_gpu_resources() {
        let mut resources = GraphicsResources::new();
        assert!(matches!(
            resources.insert_model(ModelAsset::default()),
            Err(GraphicsResourceError::InvalidModel(_))
        ));

        let model = resources.insert_model(simple_model(1.0)).unwrap();
        let before = resources.model_revision(model).unwrap();
        resources.replace_model(model, simple_model(2.0)).unwrap();
        assert!(resources.model_revision(model).unwrap() > before);
        assert_eq!(resources.model_count(), 1);
        assert_eq!(resources.models().next().unwrap().0, model);

        resources.remove_model(model).unwrap();
        assert!(resources.model(model).is_none());
    }

    #[test]
    fn every_material_texture_dependency_is_validated_and_protected() {
        let mut resources = GraphicsResources::new();
        let textures: [TextureHandle; 4] = std::array::from_fn(|index| {
            resources
                .insert_texture(TextureAsset::solid(2, 2, Color::rgb(index as u8, 0, 0)))
                .unwrap()
        });
        let material = resources
            .insert_material(GraphicsMaterial {
                texture: Some(textures[0]),
                normal_texture: Some(textures[1]),
                orm_texture: Some(textures[2]),
                emissive_texture: Some(textures[3]),
                ..GraphicsMaterial::default()
            })
            .unwrap();

        for texture in textures {
            assert!(matches!(
                resources.remove_texture(texture),
                Err(GraphicsResourceError::TextureInUse {
                    texture: found_texture,
                    material: found_material,
                }) if found_texture == texture && found_material == material
            ));
        }
        resources.remove_material(material).unwrap();
        for texture in textures {
            assert!(resources.remove_texture(texture).is_ok());
        }
    }

    #[test]
    fn malformed_gpu_resources_are_rejected_at_registration() {
        let mut resources = GraphicsResources::new();
        let bad_mesh = Mesh::new(
            vec![crate::Vertex::new(
                Vec3::new(f32::NAN, 0.0, 0.0),
                Color::WHITE,
            )],
            vec![0, 0, 0],
        );
        assert!(matches!(
            resources.insert_mesh(bad_mesh),
            Err(GraphicsResourceError::NonFiniteMeshVertex {
                attribute: "position",
                ..
            })
        ));

        let bad_texture = TextureAsset {
            width: 2,
            height: 2,
            pixels: vec![Color::WHITE],
            alpha: Vec::new(),
        };
        assert_eq!(
            resources.insert_texture(bad_texture),
            Err(GraphicsResourceError::TexturePixelCount {
                expected: 4,
                actual: 1,
            })
        );
    }

    #[test]
    fn backend_layout_validation_covers_indices_alpha_and_material_ranges() {
        let mut resources = GraphicsResources::new();
        let vertex = crate::Vertex::new(Vec3::ZERO, Color::WHITE);
        assert_eq!(
            resources.insert_mesh(Mesh::new(vec![vertex], vec![0, 0])),
            Err(GraphicsResourceError::MeshIndexCount { index_count: 2 })
        );
        assert_eq!(
            resources.insert_mesh(Mesh::new(vec![vertex], vec![0, 0, 1])),
            Err(GraphicsResourceError::MeshIndexOutOfBounds {
                index_offset: 2,
                index: 1,
                vertex_count: 1,
            })
        );
        assert!(matches!(
            resources.insert_texture(TextureAsset {
                width: 0,
                height: 1,
                pixels: Vec::new(),
                alpha: Vec::new(),
            }),
            Err(GraphicsResourceError::EmptyTexture)
        ));
        assert_eq!(
            resources.insert_texture(TextureAsset {
                width: 2,
                height: 2,
                pixels: vec![Color::WHITE; 4],
                alpha: vec![255; 3],
            }),
            Err(GraphicsResourceError::TextureAlphaCount {
                expected: 4,
                actual: 3,
            })
        );
        assert!(matches!(
            resources.insert_material(GraphicsMaterial {
                opacity: f32::NAN,
                ..GraphicsMaterial::default()
            }),
            Err(GraphicsResourceError::NonFiniteMaterialField { field: "opacity" })
        ));
        assert!(matches!(
            resources.insert_material(GraphicsMaterial {
                specular: 1.01,
                ..GraphicsMaterial::default()
            }),
            Err(GraphicsResourceError::MaterialFieldOutOfRange {
                field: "specular",
                ..
            })
        ));
        for (field, material) in [
            (
                "metallic",
                GraphicsMaterial {
                    metallic: -0.01,
                    ..GraphicsMaterial::default()
                },
            ),
            (
                "normal_scale",
                GraphicsMaterial {
                    normal_scale: f32::INFINITY,
                    ..GraphicsMaterial::default()
                },
            ),
            (
                "occlusion_strength",
                GraphicsMaterial {
                    occlusion_strength: 1.01,
                    ..GraphicsMaterial::default()
                },
            ),
        ] {
            let error = resources.insert_material(material).unwrap_err();
            assert!(
                matches!(
                    error,
                    GraphicsResourceError::MaterialFieldOutOfRange {
                        field: found,
                        ..
                    } if found == field
                ) || matches!(
                    error,
                    GraphicsResourceError::NonFiniteMaterialField { field: found }
                        if found == field
                )
            );
        }
    }

    #[test]
    fn material_uv_scale_must_be_finite_and_positive() {
        let mut resources = GraphicsResources::new();

        assert!(matches!(
            resources.insert_material(GraphicsMaterial {
                uv_scale: crate::Vec2::new(0.0, 1.0),
                ..GraphicsMaterial::default()
            }),
            Err(GraphicsResourceError::MaterialFieldOutOfRange {
                field: "uv_scale.x",
                ..
            })
        ));
        assert!(matches!(
            resources.insert_material(GraphicsMaterial {
                uv_scale: crate::Vec2::new(1.0, f32::NAN),
                ..GraphicsMaterial::default()
            }),
            Err(GraphicsResourceError::NonFiniteMaterialField {
                field: "uv_scale.y"
            })
        ));
    }

    #[test]
    fn registry_iteration_is_stable_slot_order() {
        let mut resources = GraphicsResources::new();
        let a = resources
            .insert_mesh(Mesh::cube(1.0, Color::WHITE))
            .unwrap();
        let b = resources
            .insert_mesh(Mesh::cube(2.0, Color::WHITE))
            .unwrap();
        let c = resources
            .insert_mesh(Mesh::cube(3.0, Color::WHITE))
            .unwrap();
        resources.remove_mesh(b).unwrap();
        let d = resources
            .insert_mesh(Mesh::cube(4.0, Color::WHITE))
            .unwrap();

        let handles = resources
            .meshes()
            .map(|(handle, _, _)| handle)
            .collect::<Vec<_>>();
        assert_eq!(handles, vec![a, d, c]);
    }

    #[test]
    fn handles_cannot_resolve_in_a_foreign_registry() {
        let mut first = GraphicsResources::new();
        let first_handle = first.insert_mesh(Mesh::cube(1.0, Color::WHITE)).unwrap();
        let mut second = GraphicsResources::new();
        let second_handle = second.insert_mesh(Mesh::cube(1.0, Color::WHITE)).unwrap();

        assert_eq!(first_handle.slot(), second_handle.slot());
        assert_eq!(first_handle.generation(), second_handle.generation());
        assert_ne!(first_handle.domain(), second_handle.domain());
        assert!(second.mesh(first_handle).is_none());
        assert!(first.mesh(second_handle).is_none());

        let foreign_texture = first
            .insert_texture(TextureAsset::solid(1, 1, Color::WHITE))
            .unwrap();
        assert_eq!(
            second.insert_material(GraphicsMaterial {
                texture: Some(foreign_texture),
                ..GraphicsMaterial::default()
            }),
            Err(GraphicsResourceError::MissingMaterialTexture {
                texture: foreign_texture,
            })
        );

        for material in [
            GraphicsMaterial {
                normal_texture: Some(foreign_texture),
                ..GraphicsMaterial::default()
            },
            GraphicsMaterial {
                orm_texture: Some(foreign_texture),
                ..GraphicsMaterial::default()
            },
            GraphicsMaterial {
                emissive_texture: Some(foreign_texture),
                ..GraphicsMaterial::default()
            },
        ] {
            assert_eq!(
                second.insert_material(material),
                Err(GraphicsResourceError::MissingMaterialTexture {
                    texture: foreign_texture,
                })
            );
        }
    }
}
