use super::{AssetLinkSink, always_array, follow_name};
use crate::size as sz;
use crate::zone::{
    Ptr, Result, XFILE_BLOCK_LARGE, XFILE_BLOCK_PHYSICAL, XFILE_BLOCK_VIRTUAL, ZonePtr, ZoneStream,
};

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct SndBankFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        header(s, p, 4, sz::SND_BANK);
        alias_count: usize = s.u32_at(p, 4)? as usize;
        radverb_count: usize = s.u32_at(p, 0x18)? as usize;
        snapshot_count: usize = s.u32_at(p, 0x20)? as usize;
        #[block(XFILE_BLOCK_VIRTUAL)]
        {
            #[string(0)] _name: Option<Ptr>;
            #[custom(load_alias_lists(s, links, p.at(8), alias_count)?)] _aliases: ();
            #[custom(always_array(s, p.at(12), 4, sz::SND_INDEX_ENTRY * alias_count)?)] _indices: Option<Ptr>;
            #[custom(always_array(s, p.at(0x1c), 4, sz::SND_RADVERB * radverb_count)?)] _radverbs: Option<Ptr>;
            #[custom(always_array(s, p.at(0x24), 4, sz::SND_SNAPSHOT * snapshot_count)?)] _snapshots: Option<Ptr>;
        }
    }
}

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct SndDriverGlobalsFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        header(s, p, 4, sz::SND_DRIVER_GLOBALS);
        #[block(XFILE_BLOCK_VIRTUAL)]
        {
            #[string(0)] _name: Option<Ptr>;
            #[custom(load_driver_global_arrays(s, links, p)?)] _arrays: ();
        }
    }
}

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct SndPatchFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        header(s, p, 4, sz::SND_PATCH);
        element_count: usize = s.u32_at(p, 4)? as usize;
        file_count: usize = s.u32_at(p, 12)? as usize;
        #[block(XFILE_BLOCK_VIRTUAL)]
        {
            #[string(0)] _name: Option<Ptr>;
            #[custom(always_array(s, p.at(8), 4, 4 * element_count)?)] _elements: Option<Ptr>;
            #[custom(load_sound_files(s, links, p.at(16), file_count)?)] _files: ();
        }
    }
}

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct AliasListFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        embedded(s, p);
        {
            #[string(sz::SND_ALIAS_LIST_NAME_OFF)] _name: Option<Ptr>;
            #[custom(s.i32_at(p, sz::SND_ALIAS_LIST_COUNT_OFF)?.max(0) as usize)] count: usize;
            #[custom(load_aliases(s, links, p.at(sz::SND_ALIAS_LIST_HEAD_OFF), count)?)] head: Option<Ptr>;
            #[custom(links.capture_sound(s, p, count, head)?)] _capture: ();
        }
    }
}

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct AliasFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        embedded(s, p);
        {
            #[string(sz::SND_ALIAS_NAME_OFF)] _name: Option<Ptr>;
            #[string(sz::SND_ALIAS_SUBTITLE_OFF)] _subtitle: Option<Ptr>;
            #[string(sz::SND_ALIAS_SECONDARY_OFF)] _secondary: Option<Ptr>;
            #[custom(load_alias_sound_file(s, links, p)?)] _sound_file: ();
        }
    }
}

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct LoadedSoundFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        embedded(s, p);
        {
            #[string(sz::LOADED_SOUND_NAME_OFF)] _name: Option<Ptr>;
            #[custom(load_snd_asset(s, p.at(sz::LOADED_SOUND_ASSET_OFF))?)] pcm: Option<Ptr>;
            #[custom(s.u32_at(p.at(sz::LOADED_SOUND_ASSET_OFF), sz::SND_ASSET_DATA_SIZE_OFF)? as usize)] data_len: usize;
            #[custom(links.capture_loaded_sound(s, p, pcm.unwrap_or(p), pcm.map_or(0, |_| data_len))?)] _capture: ();
        }
    }
}

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct StreamedSoundFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        embedded(s, p);
        {
            #[string(sz::STREAMED_SOUND_FILENAME_OFF)] _filename: Option<Ptr>;
            #[custom(load_primed_sound_ptr(s, p.at(4))?)] _primed: ();
        }
    }
}

pub(super) fn load_snd_bank(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink) -> Result<()> {
    SndBankFields::read(s, links).map(|_| ())
}

pub(super) fn load_snd_driver_globals(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
) -> Result<()> {
    SndDriverGlobalsFields::read(s, links).map(|_| ())
}

pub(super) fn load_snd_patch(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink) -> Result<()> {
    SndPatchFields::read(s, links).map(|_| ())
}

fn load_alias_lists(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    slot: Ptr,
    count: usize,
) -> Result<()> {
    if let Some(aliases) = always_array(s, slot, 4, sz::SND_ALIAS_LIST * count)? {
        for i in 0..count {
            AliasListFields::read(s, aliases.at(i * sz::SND_ALIAS_LIST), links)?;
        }
    }
    Ok(())
}

fn load_driver_global_arrays(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    p: Ptr,
) -> Result<()> {
    for (count_offset, pointer_offset, stride) in sz::SND_DRIVER_GLOBAL_ARRAYS {
        let count = s.u32_at(p, count_offset)? as usize;
        let rows = always_array(s, p.at(pointer_offset), 4, stride * count)?;
        match (pointer_offset, rows) {
            (8, Some(rows)) => links.capture_snd_groups(s, rows, count)?,
            (16, Some(rows)) => links.capture_snd_curves(s, rows, count)?,
            _ => {}
        }
    }
    Ok(())
}

fn load_sound_files(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    slot: Ptr,
    count: usize,
) -> Result<()> {
    if s.begin_body(slot)? {
        let files = s.alloc_load(4, sz::SOUND_FILE * count)?;
        s.fixup_slot(slot, files)?;
        for i in 0..count {
            load_sound_file(s, links, files.at(i * sz::SOUND_FILE))?;
        }
    }
    Ok(())
}

fn load_aliases(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    slot: Ptr,
    count: usize,
) -> Result<Option<Ptr>> {
    let mut head = None;
    if s.begin_body(slot)? {
        let aliases = s.alloc_load(4, sz::SND_ALIAS * count)?;
        s.fixup_slot(slot, aliases)?;
        head = Some(aliases);
        for i in 0..count {
            AliasFields::read(s, aliases.at(i * sz::SND_ALIAS), links)?;
        }
    }
    Ok(head)
}

fn load_alias_sound_file(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    p: Ptr,
) -> Result<()> {
    let slot = p.at(sz::SND_ALIAS_SOUND_FILE_OFF);
    if s.begin_body(slot)? {
        let file = s.alloc_load(4, sz::SOUND_FILE)?;
        s.fixup_slot(slot, file)?;
        load_sound_file(s, links, file)?;
    }
    Ok(())
}

fn load_sound_file(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink, p: Ptr) -> Result<()> {
    let ty = s.u8_at(p, sz::SOUND_FILE_TYPE_OFF)?;
    let slot = p.at(sz::SOUND_FILE_UNION_OFF);
    if !s.begin_body(slot)? {
        return Ok(());
    }
    if ty == sz::SAT_LOADED {
        let loaded = s.alloc_load(4, sz::LOADED_SOUND)?;
        s.fixup_slot(slot, loaded)?;
        LoadedSoundFields::read(s, loaded, links)?;
        links.bind_last_loaded_to_sound_file(p)?;
    } else {
        let streamed = s.alloc_load(4, sz::STREAMED_SOUND)?;
        s.fixup_slot(slot, streamed)?;
        StreamedSoundFields::read(s, streamed)?;
        let name = cstr_at(s, streamed, sz::STREAMED_SOUND_FILENAME_OFF).unwrap_or("");
        links.bind_streamed_sound_file(p, "", name)?;
    }
    Ok(())
}

fn load_snd_asset(s: &mut ZoneStream<'_>, p: Ptr) -> Result<Option<Ptr>> {
    let seek_count = s.u32_at(p, sz::SND_ASSET_SEEK_TABLE_COUNT_OFF)? as usize;
    let data_size = s.u32_at(p, sz::SND_ASSET_DATA_SIZE_OFF)? as usize;
    always_array(s, p.at(sz::SND_ASSET_SEEK_TABLE_OFF), 4, 4 * seek_count)?;

    s.push(XFILE_BLOCK_LARGE)?;
    s.push(XFILE_BLOCK_PHYSICAL)?;
    let pcm = always_array(s, p.at(sz::SND_ASSET_DATA_OFF), 2048, data_size)?;
    s.pop()?;
    s.pop()?;
    Ok(pcm)
}

fn load_primed_sound_ptr(s: &mut ZoneStream<'_>, slot: Ptr) -> Result<()> {
    if s.begin_body(slot)? {
        let primed = s.alloc_load(4, sz::PRIMED_SOUND)?;
        s.fixup_slot(slot, primed)?;
        load_primed_sound(s, primed)?;
    }
    Ok(())
}

fn load_primed_sound(s: &mut ZoneStream<'_>, p: Ptr) -> Result<()> {
    follow_name(s, p, 0)?;
    let size = s.u32_at(p, 8)? as usize;
    s.push(XFILE_BLOCK_LARGE)?;
    always_array(s, p.at(4), 2048, size)?;
    s.pop()?;
    Ok(())
}

fn cstr_at<'a>(s: &'a ZoneStream<'_>, parent: Ptr, field: usize) -> Option<&'a str> {
    match s.ptr_at(parent, field).ok()? {
        ZonePtr::Offset(q) => s.cstr(s.resolve_alias(q)).ok(),
        ZonePtr::Null => Some(""),
        _ => None,
    }
}
