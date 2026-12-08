#[macro_export]
macro_rules! zone_struct {
    (
        #[family(t6)]
        compiled $name:expr, root: $root:expr, align: $align:expr, vars: $vars:expr,
        loads: [$($load:expr),* $(,)?]
        $(, arrays: [$(($asize:expr, $aload:expr)),* $(,)?])?
        $(, ptrs: [$($ptr:expr),* $(,)?])?
        $(,)?
    ) => {{
        const _: () = $crate::zone_struct!(@family t6);
        AssetSchema {
            name: $name,
            root: $root,
            root_in_temp: true,
            root_align: Num($align),
            var_count: $vars,
            loads: &[$($load),*],
            arrays: &[$($(ArrayFn { size: $asize, load: $aload }),*)?],
            ptr_arrays: &[$($($ptr),*)?],
        }
    }};
    (
        #[family($($family:ident),+ $(,)?)]
        $vis:vis struct $name:ident {
            stream: $stream:ty,
            result: $result:ident,
            pointer: $ptr:ty,
            $(context($context:ident : $context_ty:ty);)*
            header($s:ident, $p:ident, $align:expr, $size:expr);
            $($field:ident : $field_ty:ty = $read:expr;)*
            $(
                #[block($block:expr)]
                {
                    $(#[ $kind:ident($value:expr)] $member:ident : $member_ty:ty;)*
                }
            )+
        }
    ) => {
        $(const _: () = $crate::zone_struct!(@family $family);)+
        $vis struct $name {
            pub parent: $ptr,
            $(pub $field: $field_ty,)*
            $($(pub $member: $member_ty,)*)+
        }

        impl $name {
            $vis fn read($s: &mut $stream $(, $context: $context_ty)*) -> $result<Self> {
                let $p = $s.alloc_load($align, $size)?;
                $(let $field: $field_ty = $read;)*
                $(
                    let ($($member,)*) = $s.with_block($block, |$s| {
                        $(let $member: $member_ty =
                            $crate::zone_struct!(@field $s, $p, $kind, $value);)*
                        Ok(($($member,)*))
                    })?;
                )+
                Ok(Self {
                    parent: $p,
                    $($field,)*
                    $($($member,)*)+
                })
            }
        }
    };
    (
        #[family($($family:ident),+ $(,)?)]
        $vis:vis struct $name:ident {
            stream: $stream:ty,
            result: $result:ident,
            pointer: $ptr:ty,
            $(context($context:ident : $context_ty:ty);)*
            embedded($s:ident, $p:ident);
            $($field:ident : $field_ty:ty = $read:expr;)*
            $(
                #[block($block:expr)]
                {
                    $(#[ $kind:ident($value:expr)] $member:ident : $member_ty:ty;)*
                }
            )+
        }
    ) => {
        $(const _: () = $crate::zone_struct!(@family $family);)+
        $vis struct $name {
            $(pub $field: $field_ty,)*
            $($(pub $member: $member_ty,)*)+
        }

        impl $name {
            $vis fn read($s: &mut $stream, $p: $ptr $(, $context: $context_ty)*) -> $result<Self> {
                $(let $field: $field_ty = $read;)*
                $(
                    let ($($member,)*) = $s.with_block($block, |$s| {
                        $(let $member: $member_ty =
                            $crate::zone_struct!(@field $s, $p, $kind, $value);)*
                        Ok(($($member,)*))
                    })?;
                )+
                Ok(Self { $($field,)* $($($member,)*)+ })
            }
        }
    };
    (
        #[family($($family:ident),+ $(,)?)]
        $vis:vis struct $name:ident {
            stream: $stream:ty,
            result: $result:ident,
            pointer: $ptr:ty,
            $(context($context:ident : $context_ty:ty);)*
            embedded($s:ident, $p:ident);
            $($field:ident : $field_ty:ty = $read:expr;)*
            {
                $(#[ $kind:ident($value:expr)] $member:ident : $member_ty:ty;)*
            }
        }
    ) => {
        $(const _: () = $crate::zone_struct!(@family $family);)+
        $vis struct $name {
            $(pub $field: $field_ty,)*
            $(pub $member: $member_ty,)*
        }

        impl $name {
            $vis fn read($s: &mut $stream, $p: $ptr $(, $context: $context_ty)*) -> $result<Self> {
                $(let $field: $field_ty = $read;)*
                $(let $member: $member_ty =
                    $crate::zone_struct!(@field $s, $p, $kind, $value);)*
                Ok(Self { $($field,)* $($member,)* })
            }
        }
    };
    (@family iw4) => { () };
    (@family iw5) => { () };
    (@family t5) => { () };
    (@family t6) => { () };
    (@field $s:ident, $p:ident, string, $offset:expr) => {
        $s.follow_string($p, $offset)?
    };
    (@field $s:ident, $p:ident, array, $layout:expr) => {{
        let (offset, align, elem, count) = $layout;
        $s.plain_array($p, offset, align, elem, count)?
    }};
    (@field $s:ident, $p:ident, bytes, $layout:expr) => {{
        let (offset, align, count) = $layout;
        $s.plain_array($p, offset, align, 1, count)?
    }};
    (@field $s:ident, $p:ident, custom, $expression:expr) => {
        $expression
    };
}

#[macro_export]
macro_rules! raw_file_layout {
    ($stream:ty, $result:ident, $ptr:ty, $size:expr, $block:expr) => {
        $crate::zone_struct! {
            #[family(iw4, iw5)]
            struct RawFileFields {
                stream: $stream,
                result: $result,
                pointer: $ptr,
                header(s, p, 4, s.layout($size, 24));
                compressed: bool = s.i32_at(p, s.layout(4, 8))? > 0;
                bytes: usize = {
                    let compressed_len = s.i32_at(p, s.layout(4, 8))?;
                    let len = s.i32_at(p, s.layout(8, 12))?;
                    if compressed { compressed_len as usize }
                    else if len >= 0 { (len as usize).saturating_add(1) }
                    else { 0 }
                };
                #[block($block)]
                {
                    #[string(0)] _name: Option<$ptr>;
                    #[bytes((s.layout(12, 16), 1, bytes))] data: Option<$ptr>;
                }
            }
        }
    };
}

/// VIRTUAL-block trigger tables embedded in MapEnts and AddonMapEnts.
#[macro_export]
macro_rules! map_trigger_layout {
    ($stream:ty, $result:ident, $ptr:ty, $sizes:ident, $geometry:ty) => {
        $crate::zone_struct! {
            #[family(iw4, iw5)]
            struct MapTriggerRows {
                stream: $stream,
                result: $result,
                pointer: $ptr,
                embedded(s, p);
                trigger_model_count: usize = s.i32_at(p, 0)?.max(0) as usize;
                trigger_hull_count: usize = s.i32_at(p, s.layout(8, 16))?.max(0) as usize;
                trigger_slab_count: usize = s.i32_at(p, s.layout(16, 32))?.max(0) as usize;
                {
                    #[array((s.layout(4, 8), 4, $sizes::TRIGGER_MODEL, trigger_model_count))] trigger_models: Option<$ptr>;
                    #[array((s.layout(12, 24), 4, $sizes::TRIGGER_HULL, trigger_hull_count))] trigger_hulls: Option<$ptr>;
                    #[array((s.layout(20, 40), 4, $sizes::TRIGGER_SLAB, trigger_slab_count))] trigger_slabs: Option<$ptr>;
                }
            }
        }
        fn load_map_triggers(s: &mut $stream, p: $ptr) -> $result<$geometry> {
            let MapTriggerRows {
                trigger_models, trigger_model_count, trigger_hulls, trigger_hull_count,
                trigger_slabs, trigger_slab_count,
            } = MapTriggerRows::read(s, p)?;
            type Geometry = $geometry;
            Ok(Geometry {
                trigger_models, trigger_model_count, trigger_hulls, trigger_hull_count,
                trigger_slabs, trigger_slab_count, ..Default::default()
            })
        }
    };
}
