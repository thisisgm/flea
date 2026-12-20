use super::*;
use std::ops::{Deref, DerefMut};

pub(super) struct Builder {
    model: Model,
    source_triangles: usize,
    pub max_input: usize,
    pub max_expanded: usize,
    pub max_triangles: usize,
    pub max_segments: usize,
    pub prefer_embedded: bool,
    pub listing: bool,
}

impl Builder {
    pub fn preview(format: &str) -> Self {
        Self {
            model: Model {
                format: format.into(),
                ..Model::default()
            },
            source_triangles: 0,
            max_input: MAX_INPUT,
            max_expanded: MAX_EXPANDED,
            max_triangles: MAX_TRIANGLES,
            max_segments: MAX_SEGMENTS,
            prefer_embedded: false,
            listing: false,
        }
    }

    pub fn thumbnail(format: &str, prefer_embedded: bool) -> Self {
        Self {
            max_input: THUMB_INPUT,
            max_expanded: THUMB_EXPANDED,
            max_triangles: THUMB_GEOMETRY,
            max_segments: THUMB_GEOMETRY,
            prefer_embedded,
            listing: true,
            ..Self::preview(format)
        }
    }

    pub fn finish(self) -> Model {
        self.model
    }

    pub fn admit_triangles(&self, count: usize) -> Result<()> {
        if count > self.max_triangles - self.triangles.len() {
            return Err("3D triangle count exceeds its bound".into());
        }
        Ok(())
    }

    pub fn triangle(
        &mut self,
        vertices: [u32; 3],
        colors: [Option<Color>; 3],
        material: Option<u32>,
    ) -> Result<()> {
        self.admit_triangles(1)?;
        self.model.triangle(vertices, colors, material)
    }

    pub fn charge_source_triangles(&mut self, count: usize) -> Result<()> {
        // Preview historically limits the instantiated build rather than unused resources.
        if self.listing {
            self.source_triangles = self
                .source_triangles
                .checked_add(count)
                .filter(|&total| total <= self.max_triangles)
                .ok_or("3MF source triangle count exceeds its bound")?;
        }
        Ok(())
    }
}

impl Deref for Builder {
    type Target = Model;

    fn deref(&self) -> &Self::Target {
        &self.model
    }
}

impl DerefMut for Builder {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.model
    }
}

pub(super) trait ModelExt {
    fn facts(&self, plate: Option<usize>) -> Facts;
    fn slicer(&self, plate: Option<usize>) -> SlicerFacts;
    fn object(&mut self, name: &str, plate: u32, first: usize, transform: Transform) -> Result<()>;
    fn metadata(&mut self, key: &str, value: &str);
    fn thumbnail(&mut self, plate: Option<u32>, format: &str, bytes: Vec<u8>) -> Result<()>;
}

impl ModelExt for Model {
    fn facts(&self, plate: Option<usize>) -> Facts {
        facts::measure(self, plate)
    }
    fn slicer(&self, plate: Option<usize>) -> SlicerFacts {
        slicer::facts(self, plate)
    }

    fn object(&mut self, name: &str, plate: u32, first: usize, transform: Transform) -> Result<()> {
        if self.objects.len() >= MAX_OBJECTS {
            return Err("too many 3D objects".into());
        }
        if name.len() > MAX_NAME_BYTES {
            return Err("3D object name exceeds its bound".into());
        }
        self.objects.push(Object {
            name: name.into(),
            plate,
            first_triangle: first as u32,
            triangle_count: (self.triangles.len() - first) as u32,
            transform,
        });
        Ok(())
    }

    fn metadata(&mut self, key: &str, value: &str) {
        if (self.metadata.len() < MAX_METADATA_ENTRIES || self.metadata.contains_key(key.trim()))
            && key.len() <= MAX_METADATA_KEY_BYTES
            && value.len() <= MAX_METADATA_VALUE_BYTES
        {
            self.metadata.insert(key.trim().into(), value.trim().into());
        }
    }

    fn thumbnail(&mut self, plate: Option<u32>, format: &str, bytes: Vec<u8>) -> Result<()> {
        if self.thumbnails.len() >= MAX_THUMBNAILS || bytes.len() > MAX_THUMBNAIL {
            return Err("3D thumbnail exceeds its bound".into());
        }
        self.thumbnails.push(Thumbnail {
            plate,
            format: format.into(),
            bytes,
        });
        Ok(())
    }
}
