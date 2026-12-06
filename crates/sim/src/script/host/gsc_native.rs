use super::args;
use crate::script::Value;

/// Typed conversion from a GSC positional argument slot.
pub trait FromGscArg: Sized {
    fn from_gsc_arg(args: &[Value], index: usize) -> Result<Self, String>;
}

impl FromGscArg for f32 {
    fn from_gsc_arg(args: &[Value], index: usize) -> Result<Self, String> {
        args::float(args, index)
    }
}

impl FromGscArg for i32 {
    fn from_gsc_arg(args: &[Value], index: usize) -> Result<Self, String> {
        args::int(args, index)
    }
}

impl FromGscArg for bool {
    fn from_gsc_arg(args: &[Value], index: usize) -> Result<Self, String> {
        Ok(args::int(args, index)? != 0)
    }
}

impl FromGscArg for [f32; 3] {
    fn from_gsc_arg(args: &[Value], index: usize) -> Result<Self, String> {
        args::vector(args, index)
    }
}

impl FromGscArg for String {
    fn from_gsc_arg(args: &[Value], index: usize) -> Result<Self, String> {
        args::string(args, index)
    }
}

impl FromGscArg for Value {
    fn from_gsc_arg(args: &[Value], index: usize) -> Result<Self, String> {
        Ok(args::arg(args, index)?.clone())
    }
}

impl<T: FromGscArg> FromGscArg for Option<T> {
    fn from_gsc_arg(args: &[Value], index: usize) -> Result<Self, String> {
        match args.get(index) {
            None | Some(Value::Undefined) => Ok(None),
            Some(_) => T::from_gsc_arg(args, index).map(Some),
        }
    }
}

/// Typed conversion into a GSC native return value.
pub trait IntoGscReturn {
    fn into_gsc_return(self) -> Result<Value, String>;
}

impl IntoGscReturn for () {
    fn into_gsc_return(self) -> Result<Value, String> {
        Ok(Value::Undefined)
    }
}

impl IntoGscReturn for bool {
    fn into_gsc_return(self) -> Result<Value, String> {
        Ok(Value::Int(i32::from(self)))
    }
}

impl IntoGscReturn for i32 {
    fn into_gsc_return(self) -> Result<Value, String> {
        Ok(Value::Int(self))
    }
}

impl IntoGscReturn for f32 {
    fn into_gsc_return(self) -> Result<Value, String> {
        Ok(Value::Float(self))
    }
}

impl IntoGscReturn for [f32; 3] {
    fn into_gsc_return(self) -> Result<Value, String> {
        Ok(Value::Vector(self))
    }
}

impl IntoGscReturn for String {
    fn into_gsc_return(self) -> Result<Value, String> {
        Ok(Value::String(self.into()))
    }
}

impl IntoGscReturn for Value {
    fn into_gsc_return(self) -> Result<Value, String> {
        Ok(self)
    }
}

impl<T: IntoGscReturn> IntoGscReturn for Result<T, String> {
    fn into_gsc_return(self) -> Result<Value, String> {
        self?.into_gsc_return()
    }
}

/// Register typed GSC engine functions without manual `args::*` unpacking or `Value::*` wrapping.
macro_rules! gsc_native_fns {
    ($registry:expr; $(
        $name:literal => fn($world:pat_param $(, $arg:ident : $ty:ty)* $(,)?) $body:block
    )*) => {
        $(
            $registry.register(crate::script::Namespace::Function, $name, |$world, _, _args| {
                #[allow(unused_mut, unused_variables)]
                let mut _idx: usize = 0;
                $(
                    let $arg: $ty = <$ty as crate::script::host::gsc_native::FromGscArg>::from_gsc_arg(_args, _idx)?;
                    _idx += 1;
                )*
                let _ = _idx;
                crate::script::host::gsc_native::IntoGscReturn::into_gsc_return({ $body })
            });
        )*
    };
}

/// Register typed GSC entity methods without manual `args::*` unpacking or `Value::*` wrapping.
#[allow(unused_macros)]
macro_rules! gsc_native_methods {
    ($registry:expr; $(
        $name:literal => fn($world:pat_param, $receiver:pat_param $(, $arg:ident : $ty:ty)* $(,)?) $body:block
    )*) => {
        $(
            $registry.register(crate::script::Namespace::Method, $name, |$world, $receiver, _args| {
                #[allow(unused_mut, unused_variables)]
                let mut _idx: usize = 0;
                $(
                    let $arg: $ty = <$ty as crate::script::host::gsc_native::FromGscArg>::from_gsc_arg(_args, _idx)?;
                    _idx += 1;
                )*
                let _ = _idx;
                crate::script::host::gsc_native::IntoGscReturn::into_gsc_return({ $body })
            });
        )*
    };
}

#[allow(unused_imports)]
pub(crate) use {gsc_native_fns, gsc_native_methods};
