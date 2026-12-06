//! Entity dictionaries cooked to flat range rows and one UTF-8 string table.
//! The simulation receives the same ordered key/value pairs without reparsing
//! the authored text or retaining a second copy of that text.
use asset_transport::cooked_bundle::{CookedBundle, CookedRows};
use std::sync::Arc;

pub(crate) type Entities = Vec<Vec<(String, String)>>;

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct CookedEntityData {
    pub rows: Entities,
    pub asset_names: std::collections::BTreeSet<String>,
}
const KIND: &str = "map_entities";
const VERSION: u32 = 1;

fn read(key: &str) -> Option<CookedEntityData> {
    let bundle = Arc::new(CookedBundle::open_cached(KIND, key, VERSION)?);
    let entities = CookedRows::<[u32; 2]>::from_section(bundle.clone(), 1)?;
    let pairs = CookedRows::<[u32; 4]>::from_section(bundle.clone(), 2)?;
    let strings = bundle.section(3)?;
    let get_string = |start: u32, len: u32| -> Option<String> {
        let start = start as usize;
        let end = start.checked_add(len as usize)?;
        Some(
            std::str::from_utf8(strings.get(start..end)?)
                .ok()?
                .to_owned(),
        )
    };
    let mut cursor = 0usize;
    let mut output = Vec::with_capacity(entities.len());
    for &[start, count] in entities.iter() {
        let start = start as usize;
        if start != cursor {
            return None;
        }
        let end = start.checked_add(count as usize)?;
        let entries = pairs
            .get(start..end)?
            .iter()
            .map(|&[ks, kl, vs, vl]| Some((get_string(ks, kl)?, get_string(vs, vl)?)))
            .collect::<Option<Vec<_>>>()?;
        output.push(entries);
        cursor = end;
    }
    if cursor != pairs.len() {
        return None;
    }
    let name_rows = CookedRows::<[u32; 2]>::from_section(bundle.clone(), 4)?;
    let names = name_rows
        .iter()
        .map(|&[start, len]| get_string(start, len))
        .collect::<Option<std::collections::BTreeSet<_>>>()?;
    Some(CookedEntityData {
        rows: output,
        asset_names: names,
    })
}

fn write(key: &str, data: &CookedEntityData) -> Option<()> {
    let entities = &data.rows;
    let mut ranges = Vec::<[u32; 2]>::with_capacity(entities.len());
    let mut pairs = Vec::<[u32; 4]>::new();
    let mut strings = Vec::new();
    let mut intern = |s: &str| -> Option<(u32, u32)> {
        let start = u32::try_from(strings.len()).ok()?;
        let len = u32::try_from(s.len()).ok()?;
        strings.extend_from_slice(s.as_bytes());
        Some((start, len))
    };
    for entity in entities {
        ranges.push([
            u32::try_from(pairs.len()).ok()?,
            u32::try_from(entity.len()).ok()?,
        ]);
        for (key, value) in entity {
            let (ks, kl) = intern(key)?;
            let (vs, vl) = intern(value)?;
            pairs.push([ks, kl, vs, vl]);
        }
    }
    let names = data
        .asset_names
        .iter()
        .map(|s| {
            let (start, len) = intern(s)?;
            Some([start, len])
        })
        .collect::<Option<Vec<_>>>()?;
    CookedBundle::write_cached(
        KIND,
        key,
        VERSION,
        [
            (1, bytemuck::cast_slice(&ranges)),
            (2, bytemuck::cast_slice(&pairs)),
            (3, &strings),
            (4, bytemuck::cast_slice(&names)),
        ],
    )
    .ok()
}

pub(crate) fn load(text: &str) -> CookedEntityData {
    let key = asset_transport::cooked_vault::cooked_cas_key(
        KIND,
        &[&VERSION.to_le_bytes(), text.as_bytes()],
    );
    if let Some(entities) = read(&key) {
        return entities;
    }
    let mut asset_names = std::collections::BTreeSet::new();
    crate::script_sources::quoted_names(text.as_bytes(), &mut asset_names);
    let data = CookedEntityData {
        rows: asset_core::parse_entity_string(text),
        asset_names,
    };
    let _ = write(&key, &data);
    data
}
