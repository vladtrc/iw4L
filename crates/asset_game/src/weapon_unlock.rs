use crate::{CapturedStringTable, FamilyId};
pub trait WeaponUnlockContent {
    fn tables(&self) -> &[(FamilyId, CapturedStringTable)];
    fn contains_family(&self, namespace: FamilyId, name: &str) -> bool;
}
pub type WeaponUnlockDecoder =
    fn(
        &dyn WeaponUnlockContent,
        FamilyId,
        &str,
    ) -> Result<gamemode_iw4::progression::UnlockRequirement, &'static str>;

pub fn reference_weapon_unlock(
    content: &dyn WeaponUnlockContent,
    namespace: FamilyId,
    name: &str,
) -> Result<gamemode_iw4::progression::UnlockRequirement, &'static str> {
    let table = content
        .tables()
        .iter()
        .rev()
        .find(|(ns, t)| *ns == namespace && t.name.eq_ignore_ascii_case("mp/unlockTable.csv"))
        .ok_or("unlock.missing_table")?;
    let row = table
        .1
        .lookup_row_in_col(0, name)
        .or_else(|| table.1.lookup_row_in_col(0, &format!("{name}_mp")))
        .or_else(|| {
            table
                .1
                .lookup_row_in_col(0, &format!("specialty_{}", name.replace('_', "")))
        });
    let Some(row) = row else {
        let perk = content.tables().iter().any(|(ns, t)| {
            *ns == namespace
                && t.name.eq_ignore_ascii_case("mp/perkTable.csv")
                && t.lookup_row_in_col(1, name).is_some()
        });
        return if perk || content.contains_family(namespace, name) {
            Ok(Default::default())
        } else {
            Err("unlock.missing_item")
        };
    };
    gamemode_iw4::progression::UnlockRequirement::capture(
        table.1.cell(row, 2),
        table.1.cell(row, 3),
    )
}

pub fn stats_weapon_unlock_row<'a>(
    content: &'a dyn WeaponUnlockContent,
    namespace: FamilyId,
    name: &str,
) -> Result<
    (
        &'a CapturedStringTable,
        i32,
        gamemode_iw4::progression::UnlockRequirement,
    ),
    &'static str,
> {
    let table = &content
        .tables()
        .iter()
        .rev()
        .find(|(ns, t)| *ns == namespace && t.name.eq_ignore_ascii_case("mp/statsTable.csv"))
        .ok_or("unlock.missing_table")?
        .1;
    let row = table
        .lookup_row_in_col(4, name)
        .or_else(|| table.lookup_row_in_col(4, &format!("{name}_mp")))
        .ok_or("unlock.missing_item")?;
    let rank = table.cell(row, 10);
    let requirement = gamemode_iw4::progression::UnlockRequirement::capture(
        if rank.is_empty() { "0" } else { rank },
        "",
    )?;
    Ok((table, row, requirement))
}

pub fn stats_weapon_unlock(
    content: &dyn WeaponUnlockContent,
    namespace: FamilyId,
    name: &str,
) -> Result<gamemode_iw4::progression::UnlockRequirement, &'static str> {
    stats_weapon_unlock_row(content, namespace, name).map(|(_, _, requirement)| requirement)
}
