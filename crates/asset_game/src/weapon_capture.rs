use std::any::Any;

/// Native captured weapon records, owned and merged by their format implementation.
pub trait WeaponCaptureData: Any + std::fmt::Debug + Send + Sync {
    fn encode_cooked(&self) -> Result<(asset_core::FamilyId, Vec<u8>), String>;
    fn clone_box(&self) -> Box<dyn WeaponCaptureData>;
    fn as_any(&self) -> &dyn Any;
    fn into_any(self: Box<Self>) -> Box<dyn Any + Send + Sync>;
    fn fill_missing(&mut self, donor: Box<dyn WeaponCaptureData>);
}
impl Clone for Box<dyn WeaponCaptureData> {
    fn clone(&self) -> Self {
        self.as_ref().clone_box()
    }
}

#[derive(Clone, Debug, Default)]
pub struct WeaponNativeCapture(Option<Box<dyn WeaponCaptureData>>);
impl WeaponNativeCapture {
    pub fn new(data: impl WeaponCaptureData) -> Self {
        Self(Some(Box::new(data)))
    }
    pub fn get<T: WeaponCaptureData>(&self) -> Option<&T> {
        self.0.as_ref()?.as_any().downcast_ref()
    }
    pub fn fill_missing(&mut self, donor: Self) {
        let Some(donor) = donor.0 else {
            return;
        };
        match self.0.as_mut() {
            Some(data) => data.fill_missing(donor),
            None => self.0 = Some(donor),
        }
    }
}

impl serde::Serialize for WeaponNativeCapture {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let value = self
            .0
            .as_ref()
            .map(|capture| capture.encode_cooked())
            .transpose()
            .map_err(serde::ser::Error::custom)?;
        serde::Serialize::serialize(&value, s)
    }
}
impl<'de> serde::Deserialize<'de> for WeaponNativeCapture {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let value =
            <Option<(asset_core::FamilyId, Vec<u8>)> as serde::Deserialize>::deserialize(d)?;
        let capture = value
            .map(|(family, bytes)| {
                let decoder = crate::weapon_policy(family)
                    .and_then(|policy| policy.capture_decode)
                    .ok_or_else(|| {
                        serde::de::Error::custom("unknown cooked weapon capture family")
                    })?;
                decoder(&bytes).map_err(serde::de::Error::custom)
            })
            .transpose()?;
        Ok(Self(capture))
    }
}
