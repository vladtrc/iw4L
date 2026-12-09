use crate::UiState;
use crate::classes::setup::ClassSlotState;
use frame::{FrameState, HostClassSlot};
use sim::match_state::PERSONAL_CLASS_SLOTS;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionClassStore {
    pub slots: Vec<ClassSlotState>,

    pub selected: usize,

    server_families: Option<frame::AssetFamilies>,
}

impl SessionClassStore {
    pub fn from_showcase(seed: u64, registry: &asset_game::EditorWeaponCatalog) -> Self {
        let admission = session::ClassWeaponAdmission::prepare(registry);
        let available = |slot: &HostClassSlot| {
            let row = session::ClassRow::from(slot);
            admission.allows(&row)
        };
        let mut slots: Vec<HostClassSlot> =
            frame::pick_showcase(seed, frame::showcase_classes().len())
                .into_iter()
                .map(HostClassSlot::from)
                .filter(&available)
                .take(PERSONAL_CLASS_SLOTS)
                .collect();
        if slots.len() < PERSONAL_CLASS_SLOTS {
            for primary in [
                "iw4:weapon/m4_mp",
                "iw4:weapon/mp5k_mp",
                "iw4:weapon/m16_mp",
                "iw4:weapon/ak47_mp",
                "iw4:weapon/rpd_mp",
            ] {
                let slot = HostClassSlot {
                    name: format!("custom_{}", slots.len() + 1),
                    primary: primary.into(),
                    primary_attachments: Vec::new(),
                    secondary: "iw4:weapon/usp_mp".into(),
                    secondary_attachments: Vec::new(),
                    lethal: "iw4:weapon/frag_grenade_mp".into(),
                    tactical: "iw4:weapon/flash_grenade_mp".into(),
                    perks: [
                        "specialty_fastreload".into(),
                        "specialty_bulletdamage".into(),
                        "specialty_bulletaccuracy".into(),
                    ],
                    deathstreak: "specialty_copycat".into(),
                    camos: Default::default(),
                };
                if available(&slot) {
                    slots.push(slot);
                }
                if slots.len() == PERSONAL_CLASS_SLOTS {
                    break;
                }
            }
        }
        if slots.len() < PERSONAL_CLASS_SLOTS {
            let families: Vec<_> = registry.weapon_families().offered().collect();
            for primary in families
                .iter()
                .filter(|family| family.slot == asset_game::FamilySlot::Primary)
            {
                let mut slot = HostClassSlot {
                    name: format!("custom_{}", slots.len() + 1),
                    primary: primary.key.asset_key(),
                    primary_attachments: Vec::new(),
                    secondary: String::new(),
                    secondary_attachments: Vec::new(),
                    lethal: String::new(),
                    tactical: String::new(),
                    perks: Default::default(),
                    deathstreak: String::new(),
                    camos: Default::default(),
                };
                if !available(&slot) {
                    continue;
                }
                for role in [
                    asset_game::FamilySlot::Secondary,
                    asset_game::FamilySlot::Lethal,
                    asset_game::FamilySlot::Tactical,
                ] {
                    for family in families.iter().filter(|family| {
                        family.slot == role && family.key.namespace == primary.key.namespace
                    }) {
                        let mut candidate = slot.clone();
                        let reference = family.key.asset_key();
                        match role {
                            asset_game::FamilySlot::Secondary => candidate.secondary = reference,
                            asset_game::FamilySlot::Lethal => candidate.lethal = reference,
                            asset_game::FamilySlot::Tactical => candidate.tactical = reference,
                            _ => unreachable!(),
                        }
                        if available(&candidate) {
                            slot = candidate;
                            break;
                        }
                    }
                }
                slots.push(slot);
                if slots.len() == PERSONAL_CLASS_SLOTS {
                    break;
                }
            }
        }
        if !slots.is_empty() {
            let available = slots.clone();
            while slots.len() < PERSONAL_CLASS_SLOTS {
                slots.push(available[slots.len() % available.len()].clone());
            }
        }
        Self {
            slots: slots.iter().map(ClassSlotState::from_host_slot).collect(),
            selected: 0,
            server_families: None,
        }
    }

    pub fn set_server_families(&mut self, families: Option<frame::AssetFamilies>) {
        self.server_families = families;
    }

    pub fn server_families(&self) -> Option<frame::AssetFamilies> {
        self.server_families.clone()
    }

    pub fn lock_reason(&self, index: usize) -> Option<String> {
        let slot = self.slots.get(index)?;
        if let Some(families) = &self.server_families {
            for reference in [&slot.primary, &slot.secondary, &slot.lethal, &slot.tactical] {
                if let Some(key) = asset_game::FamilyKey::parse(reference)
                    && !families.enabled(key.namespace.as_str())
                {
                    return Some(format!(
                        "{} assets are disabled on this server",
                        key.namespace.as_str().to_ascii_uppercase()
                    ));
                }
            }
        }
        slot.lock_reason.clone()
    }

    pub fn apply_coverage_locks(&mut self, reasons: impl IntoIterator<Item = Option<String>>) {
        for (slot, reason) in self.slots.iter_mut().zip(reasons) {
            slot.lock_reason = reason;
        }
    }
}

impl From<&ClassSlotState> for HostClassSlot {
    fn from(slot: &ClassSlotState) -> Self {
        Self {
            name: slot.name.clone(),
            primary: slot.primary.clone(),
            primary_attachments: slot.primary_attachments.clone(),
            secondary: slot.secondary.clone(),
            secondary_attachments: slot.secondary_attachments.clone(),
            lethal: slot.lethal.clone(),
            tactical: slot.tactical.clone(),
            perks: [slot.perk1.clone(), slot.perk2.clone(), slot.perk3.clone()],
            deathstreak: slot.deathstreak.clone(),
            camos: slot.camos.clone(),
        }
    }
}

pub(crate) fn sync_host_class_loadouts(frame: &mut FrameState, ui: &mut UiState) {
    let rev = ui.class_store.rev();
    if rev == ui.last_host_class_store_rev {
        return;
    }
    ui.last_host_class_store_rev = rev;
    frame.host_class_loadouts.slots = ui
        .class_store
        .get()
        .slots
        .iter()
        .map(HostClassSlot::from)
        .collect();
}

const CLASS_FILE_HEADER: &str = "iw4l-classes 1";

#[derive(Default)]
pub(crate) struct ClassStoreFile {
    path: Option<std::path::PathBuf>,
    loaded: bool,
    written: Option<String>,
    retry_at: Option<std::time::Instant>,
}

fn clean_field(value: &str) -> String {
    value.replace(['\t', '\n', '\r'], " ")
}

fn encode_slots(slots: &[ClassSlotState]) -> String {
    let mut out = String::from(CLASS_FILE_HEADER);
    out.push('\n');
    for slot in slots {
        let attachments = |list: &[String]| {
            list.iter()
                .map(|value| clean_field(value).replace(',', " "))
                .collect::<Vec<_>>()
                .join(",")
        };
        let fields = [
            clean_field(&slot.name),
            clean_field(&slot.primary),
            attachments(&slot.primary_attachments),
            clean_field(&slot.secondary),
            attachments(&slot.secondary_attachments),
            clean_field(&slot.lethal),
            clean_field(&slot.tactical),
            clean_field(&slot.perk1),
            clean_field(&slot.perk2),
            clean_field(&slot.perk3),
            clean_field(&slot.deathstreak),
        ];
        out.push_str(&fields.join("\t"));
        if slot.camos.iter().any(|camo| !camo.is_empty()) {
            for camo in &slot.camos {
                out.push('\t');
                out.push_str(&clean_field(camo));
            }
        }
        out.push('\n');
    }
    out
}

fn decode_slots(text: &str) -> Option<Vec<ClassSlotState>> {
    let mut lines = text.lines();
    if lines.next()? != CLASS_FILE_HEADER {
        return None;
    }
    let attachments = |field: &str| -> Vec<String> {
        field
            .split(',')
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let mut slots = Vec::new();
    for line in lines.filter(|line| !line.is_empty()) {
        let mut fields: Vec<&str> = line.split('\t').collect();
        let camos = match fields.as_slice() {
            [.., primary, secondary] if fields.len() == 13 => {
                let camos = [(*primary).to_owned(), (*secondary).to_owned()];
                fields.truncate(11);
                camos
            }
            _ => Default::default(),
        };
        let [
            name,
            primary,
            primary_attachments,
            secondary,
            secondary_attachments,
            lethal,
            tactical,
            perk1,
            perk2,
            perk3,
            deathstreak,
        ] = fields.as_slice()
        else {
            return None;
        };
        if slots.len() == PERSONAL_CLASS_SLOTS {
            return None;
        }
        slots.push(ClassSlotState {
            name: (*name).to_owned(),
            primary: (*primary).to_owned(),
            primary_attachments: attachments(primary_attachments),
            secondary: (*secondary).to_owned(),
            secondary_attachments: attachments(secondary_attachments),
            lethal: (*lethal).to_owned(),
            tactical: (*tactical).to_owned(),
            perk1: (*perk1).to_owned(),
            perk2: (*perk2).to_owned(),
            perk3: (*perk3).to_owned(),
            deathstreak: (*deathstreak).to_owned(),
            camos,
            lock_reason: None,
        });
    }
    (!slots.is_empty()).then_some(slots)
}

pub(crate) fn load_class_store(frame: &FrameState, ui: &mut UiState) {
    if ui.class_store_file.loaded {
        return;
    }
    let Some(identity) = frame.launch_identity.as_ref().map(|v| v.get()) else {
        return;
    };
    if identity.artifacts.as_os_str().is_empty() {
        return;
    }
    let Some(registry) = ui.class_catalog.get().resolver.0.clone() else {
        return;
    };
    let path = identity.artifacts.join("profile").join("classes.txt");
    ui.class_store_file.loaded = true;
    let generate = || {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos() as u64);
        SessionClassStore::from_showcase(seed, &registry)
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => match decode_slots(&text) {
            Some(slots) => {
                diag::info!(Ui, "classes: {} read from {}", slots.len(), path.display());
                ui.class_store_file.written = Some(encode_slots(&slots));
                let catalog = ui.class_catalog.get();
                let mut next = ui.class_store.get().clone();
                next.slots = slots;
                let mut defaults = generate().slots;
                let start = next.slots.len();
                next.slots
                    .extend(defaults.drain(start.min(defaults.len())..));
                for slot in &mut next.slots {
                    slot.lock_reason = catalog.validate_class(slot).err();
                }
                next.selected = next.selected.min(next.slots.len().saturating_sub(1));
                ui.class_store.set(next);
            }
            None => {
                ui.class_store.set(generate());
                diag::warn!(
                    Ui,
                    "classes: {} is not a class file this build reads; file preserved",
                    path.display()
                );
                return;
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let generated = generate();
            if generated.slots.is_empty() {
                ui.class_store_file.loaded = false;
                return;
            }
            ui.class_store.set(generated);
        }
        Err(error) => {
            ui.class_store.set(generate());
            diag::warn!(
                Ui,
                "classes: cannot read {}: {error}; file preserved",
                path.display()
            );
            return;
        }
    }
    ui.class_store_file.path = Some(path);
}

fn write_class_file(path: &std::path::Path, contents: &str) -> std::io::Result<()> {
    use std::io::Write;

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let pending = path.with_extension(format!("{}.tmp", std::process::id()));
    let result = (|| {
        let mut output = std::fs::File::create(&pending)?;
        output.write_all(contents.as_bytes())?;
        output.sync_all()?;
        drop(output);
        std::fs::rename(&pending, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&pending);
    }
    result
}

pub(crate) fn save_class_store(ui: &mut UiState) {
    let store_rev = ui.class_store.rev();
    let store_changed = store_rev != ui.last_saved_class_store_rev;
    if !ui.class_store_file.loaded
        || ui.class_store.get().slots.is_empty()
        || ui
            .class_store_file
            .retry_at
            .is_some_and(|at| std::time::Instant::now() < at)
    {
        return;
    }
    if !store_changed
        && ui.class_store_file.retry_at.is_none()
        && ui.class_store_file.written.is_some()
    {
        return;
    }
    let Some(path) = ui.class_store_file.path.clone() else {
        return;
    };
    let store = ui.class_store.get();
    let catalog = ui.class_catalog.get();
    let contents = encode_slots(&store.slots);
    if ui.class_store_file.written.as_ref() == Some(&contents) {
        ui.last_saved_class_store_rev = store_rev;
        return;
    }
    let saved = ui
        .class_store_file
        .written
        .as_deref()
        .and_then(decode_slots);
    for (index, slot) in store.slots.iter().enumerate() {
        if let Err(reason) = catalog.validate_class(slot) {
            let unchanged = saved
                .as_ref()
                .and_then(|slots| slots.get(index))
                .is_some_and(|old| HostClassSlot::from(old) == HostClassSlot::from(slot));
            if !unchanged {
                ui.class_store_file.retry_at = None;
                ui.last_saved_class_store_rev = store_rev;
                diag::warn!(Ui, "classes: not saved: {reason}");
                return;
            }
        }
    }
    match write_class_file(&path, &contents) {
        Ok(()) => {
            ui.class_store_file.written = Some(contents);
            ui.class_store_file.retry_at = None;
            ui.last_saved_class_store_rev = store_rev;
        }
        Err(error) => {
            diag::warn!(Ui, "classes: cannot write {}: {error}", path.display());
            ui.class_store_file.retry_at =
                Some(std::time::Instant::now() + std::time::Duration::from_secs(5));
        }
    }
}

#[derive(Default)]
pub struct EquippedClass(pub Option<usize>);
