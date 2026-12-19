use asset_game::*;
pub fn decode(
    content: &dyn WeaponUnlockContent,
    namespace: asset_core::FamilyId,
    name: &str,
) -> Result<gamemode_iw4::progression::UnlockRequirement, &'static str> {
    let (table, row, mut requirement) = stats_weapon_unlock_row(content, namespace, name)?;
    let classified = table.cell(row, 15);
    let purchases = if classified.is_empty() {
        0
    } else {
        classified
            .parse::<u32>()
            .map_err(|_| "unlock.invalid_classified")?
    };
    if purchases > 0 {
        let group = table.cell(row, 2);
        let ranks = (0..table.rows as i32)
            .filter(|&other| table.cell(other, 2) == group)
            .filter(|&other| !table.cell(other, 10).is_empty())
            .map(|other| {
                table
                    .cell(other, 10)
                    .parse::<u32>()
                    .map_err(|_| "unlock.invalid_rank")
            })
            .collect::<Result<Vec<_>, _>>()?;
        requirement.rank = ranks
            .into_iter()
            .max()
            .ok_or("unlock.missing_classified_group")?;
    }
    Ok(requirement)
}
pub const DECODER: WeaponUnlockDecoder = decode;
