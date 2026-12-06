use asset_game::*;
use asset_material::MaterialCatalog;
use ext_iw5_fastfile::{Ptr, ZonePtr, ZoneStream};
use fx_iw4::*;
use std::collections::HashMap;
pub fn capture(
    catalog: &mut FxCatalog,
    s: &ext_iw5_fastfile::ZoneStream<'_>,
    geometry: ext_iw5_fastfile::FxEffectDefGeometry,
    materials: &MaterialCatalog,
) -> ext_iw5_fastfile::Result<()> {
    let Some(name) = geometry
        .name
        .and_then(|p| s.cstr(p).ok())
        .filter(|name| !name.is_empty())
    else {
        catalog.capture_gaps += 1;
        return Ok(());
    };
    let view = FxEffectDefView {
        flags: s.i32_at(geometry.header, s.layout(4, 8))?,
        msec_looping_life: s.i32_at(geometry.header, s.layout(12, 16))?,
        looping_count: geometry.looping_count,
        one_shot_count: geometry.one_shot_count,
        emission_count: geometry.emission_count,
    };
    let mut elems = Vec::with_capacity(geometry.elem_def_count);
    if let Some(arr) = geometry.elem_defs {
        for i in 0..geometry.elem_def_count {
            let ptr = arr.at(i * s.layout(ext_iw5_fastfile::size::FX_ELEM_DEF, 288));
            let Some(elem) = capture_elem(
                &CaptureStream(s),
                ptr,
                materials,
                &HashMap::new(),
                s.layout(ext_iw5_fastfile::size::FX_ELEM_DEF, 288),
            ) else {
                catalog.capture_gaps += 1;
                return Ok(());
            };
            elems.push(elem);
        }
    } else if geometry.elem_def_count > 0 {
        catalog.capture_gaps += 1;
        return Ok(());
    }
    let namespace = crate::ID;
    catalog.insert_captured(OwnedFxEffectDef {
        namespace,
        name: name.to_owned(),
        view,
        header_raw: pack_fx_effect_header(&view),
        elems,
    });
    Ok(())
}

struct CaptureStream<'a, 'b>(&'a ZoneStream<'b>);

impl FxCaptureStream for CaptureStream<'_, '_> {
    type Error = ext_iw5_fastfile::ZoneError;
    fn layout(&self, x86: usize, x64: usize) -> usize {
        self.0.layout(x86, x64)
    }
    fn pointer_bytes(&self) -> usize {
        self.0.pointer_bytes()
    }
    fn slice_at(
        &self,
        p: Ptr,
        offset: usize,
        len: usize,
    ) -> std::result::Result<&[u8], Self::Error> {
        self.0.slice_at(p, offset, len)
    }
    fn ptr_at(&self, p: Ptr, offset: usize) -> std::result::Result<ZonePtr, Self::Error> {
        self.0.ptr_at(p, offset)
    }
    fn resolve_alias(&self, p: Ptr) -> Ptr {
        self.0.resolve_alias(p)
    }
    fn i32_at(&self, p: Ptr, offset: usize) -> std::result::Result<i32, Self::Error> {
        self.0.i32_at(p, offset)
    }
    fn cstr(&self, p: Ptr) -> std::result::Result<&str, Self::Error> {
        self.0.cstr(p)
    }
}
