use crate::{CapturedXAnim, ClipNotify, RawXAnimParts, XAnimBuild};
use asset_core::FamilyId;
use fastfile_iw4::zone::{BasicXAnimPartsGeometry, Ptr};
use std::sync::Arc;
pub fn capture_native_xanim<'a>(
    catalog: &mut XAnimBuild,
    family: FamilyId,
    geometry: BasicXAnimPartsGeometry,
    notify_stride: usize,
    cstr: impl Fn(Ptr) -> Option<&'a str>,
    script_string: impl Fn(u16) -> Option<&'a str>,
    slice: impl Fn(Ptr, usize, usize) -> Option<&'a [u8]>,
) {
    let Some(name_ptr) = geometry.name else {
        catalog.capture_gaps += 1;
        return;
    };
    let Some(name) = cstr(name_ptr) else {
        catalog.capture_gaps += 1;
        return;
    };
    if name.is_empty() {
        catalog.capture_gaps += 1;
        return;
    }

    let track_count = geometry.bone_count[9] as usize;
    let mut names = Vec::with_capacity(track_count);
    if let Some(arr) = geometry.names {
        for i in 0..track_count {
            let sid = slice(arr, i * 2, 2)
                .and_then(|b| b.try_into().ok().map(u16::from_le_bytes))
                .unwrap_or(0);
            names.push(script_string(sid).unwrap_or("").to_owned());
        }
    } else if track_count > 0 {
        catalog.capture_gaps += 1;
        return;
    }

    let mut notifies = Vec::with_capacity(geometry.notify_count);
    if let Some(arr) = geometry.notify {
        for i in 0..geometry.notify_count {
            let b = arr.at(i * notify_stride);
            let sid = slice(b, 0, 2)
                .and_then(|b| b.try_into().ok().map(u16::from_le_bytes))
                .unwrap_or(0);
            let time = slice(b, 4, 4)
                .and_then(|b| b.try_into().ok().map(f32::from_le_bytes))
                .unwrap_or(0.0);
            notifies.push(ClipNotify {
                name: script_string(sid).unwrap_or("").to_owned(),
                time,
            });
        }
    }

    let data_byte = copy_data(
        &slice,
        geometry.data_byte,
        geometry.data_byte_count,
        u8::from_le_bytes,
    );
    let data_short = copy_data(
        &slice,
        geometry.data_short,
        geometry.data_short_count,
        u16::from_le_bytes,
    );
    let data_int = copy_data(
        &slice,
        geometry.data_int,
        geometry.data_int_count,
        u32::from_le_bytes,
    );
    let random_data_short = copy_data(
        &slice,
        geometry.random_data_short,
        geometry.random_data_short_count,
        u16::from_le_bytes,
    );
    let random_data_byte = copy_data(
        &slice,
        geometry.random_data_byte,
        geometry.random_data_byte_count,
        u8::from_le_bytes,
    );
    let random_data_int = copy_data(
        &slice,
        geometry.random_data_int,
        geometry.random_data_int_count,
        u32::from_le_bytes,
    );
    let indices = if geometry.indices_are_bytes {
        copy_data(
            &slice,
            geometry.indices,
            geometry.index_count,
            u8::from_le_bytes,
        )
        .into_iter()
        .map(u16::from)
        .collect()
    } else {
        copy_data(
            &slice,
            geometry.indices,
            geometry.index_count,
            u16::from_le_bytes,
        )
    };

    catalog.insert_in(
        family,
        CapturedXAnim {
            namespace: family,
            parts: Arc::new(RawXAnimParts {
                name: name.to_owned(),
                data_byte,
                data_short,
                data_int,
                random_data_byte,
                random_data_short,
                random_data_int,
                numframes: geometry.numframes,
                flags: geometry.flags,
                bone_count: geometry.bone_count,
                framerate: geometry.framerate,
                names,
                notifies,
                indices,
                delta_trans: None,
                delta_quat2: None,
                delta_quat: None,
            }),
        },
    );
}

fn copy_data<'a, T, const N: usize>(
    slice: &impl Fn(Ptr, usize, usize) -> Option<&'a [u8]>,
    ptr: Option<Ptr>,
    count: usize,
    decode: impl Fn([u8; N]) -> T,
) -> Vec<T> {
    ptr.and_then(|p| slice(p, 0, count.checked_mul(N)?))
        .map(|bytes| {
            bytes
                .as_chunks::<N>()
                .0
                .iter()
                .copied()
                .map(decode)
                .collect()
        })
        .unwrap_or_default()
}
