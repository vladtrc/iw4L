#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LoadedBindingOrigin {
    #[default]
    Unresolved,
    AuthoredName,
    NotLoaded,
    NullAliasExactCompatibility,
    NullAliasSuffixCompatibility,
    MissingConvention,
    AmbiguousConvention {
        matches: usize,
    },
}
