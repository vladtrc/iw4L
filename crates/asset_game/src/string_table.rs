#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct CapturedStringTable {
    pub name: String,
    pub columns: usize,
    pub rows: usize,
    pub cells: Vec<String>,
}

impl CapturedStringTable {
    #[must_use]
    pub fn cell(&self, row: i32, col: i32) -> &str {
        if row < 0 || col < 0 {
            return "";
        }
        let row = row as usize;
        let col = col as usize;
        if col >= self.columns || row >= self.rows {
            return "";
        }
        self.cells
            .get(row.saturating_mul(self.columns).saturating_add(col))
            .map(String::as_str)
            .unwrap_or("")
    }

    #[must_use]
    pub fn lookup_col(&self, key: &str, col: i32) -> &str {
        match self.lookup_row(key) {
            Some(row) => self.cell(row, col),
            None => "",
        }
    }

    #[must_use]
    pub fn lookup_row(&self, key: &str) -> Option<i32> {
        self.lookup_row_in_col(0, key)
    }

    #[must_use]
    pub fn lookup_row_in_col(&self, col: i32, key: &str) -> Option<i32> {
        for row in 0..self.rows {
            if self.cell(row as i32, col).eq_ignore_ascii_case(key) {
                return Some(row as i32);
            }
        }
        None
    }
}

pub fn is_cac_table(name: &str) -> bool {
    crate::is_stats_table_name(name)
        || name.eq_ignore_ascii_case("mp/perkTable.csv")
        || name.eq_ignore_ascii_case("mp/rankTable.csv")
        || name.eq_ignore_ascii_case("mp/rankIconTable.csv")
        || name.eq_ignore_ascii_case("mp/unlockTable.csv")
        || name.eq_ignore_ascii_case("mp/unlockTableMP.csv")
        || name.eq_ignore_ascii_case("mp/attachmentTable.csv")
        || name.eq_ignore_ascii_case("mp/attachmentCombos.csv")
        || name.eq_ignore_ascii_case("mp/weaponoptions.csv")
        || name.eq_ignore_ascii_case("mp/camoTable.csv")
}

/// Decode a string-table row store using caller-provided native field geometry.
/// Native zone pointers and family-specific table admission stay with the adapter.
pub fn capture_string_table<P: Copy>(
    header: P,
    [columns_at, rows_at, cells_at, cell_stride]: [usize; 4],
    pointer: impl Fn(P, usize) -> Option<P>,
    integer: impl Fn(P, usize) -> i32,
    string: impl Fn(P) -> String,
    offset: impl Fn(P, usize) -> P,
    accept: impl Fn(&str) -> bool,
) -> Option<CapturedStringTable> {
    let name = string(pointer(header, 0)?);
    if !accept(&name) {
        return None;
    }
    let columns = integer(header, columns_at).max(0) as usize;
    let rows = integer(header, rows_at).max(0) as usize;
    let cells = pointer(header, cells_at).map_or_else(Vec::new, |array| {
        (0..columns.saturating_mul(rows))
            .map(|i| pointer(offset(array, i * cell_stride), 0).map_or_else(String::new, &string))
            .collect()
    });
    Some(CapturedStringTable {
        name,
        columns,
        rows,
        cells,
    })
}
