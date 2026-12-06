#[macro_export]
macro_rules! zone_struct {
    (
        #[family($($family:ident),+ $(,)?)]
        $vis:vis struct $name:ident {
            stream: $stream:ty,
            result: $result:ident,
            pointer: $ptr:ty,
            header($s:ident, $p:ident, $align:expr, $size:expr);
            $($field:ident : $field_ty:ty = $read:expr;)*
            #[block($block:expr)]
            {
                $(#[ $kind:ident($value:expr)] $member:ident : $member_ty:ty;)*
            }
        }
    ) => {
        $(const _: () = $crate::zone_struct!(@family $family);)+
        $vis struct $name {
            pub parent: $ptr,
            $(pub $field: $field_ty,)*
            $(pub $member: $member_ty,)*
        }

        impl $name {
            $vis fn read($s: &mut $stream) -> $result<Self> {
                let $p = $s.alloc_load($align, $size)?;
                $(let $field: $field_ty = $read;)*
                $s.push($block)?;
                $(let $member: $member_ty =
                    $crate::zone_struct!(@field $s, $p, $kind, $value);)*
                $s.pop()?;
                Ok(Self {
                    parent: $p,
                    $($field,)*
                    $($member,)*
                })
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
                    #[array((s.layout(12, 16), 1, 1, bytes))] data: Option<$ptr>;
                }
            }
        }
    };
}
