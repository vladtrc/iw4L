use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct CapturedStringTable {
    pub name: String,
    pub columns: usize,
    pub rows: usize,
    pub cells: Vec<String>,
    #[serde(skip)]
    col0_index: OnceLock<HashMap<String, i32>>,
}

impl Clone for CapturedStringTable {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            columns: self.columns,
            rows: self.rows,
            cells: self.cells.clone(),
            col0_index: OnceLock::new(),
        }
    }
}

impl CapturedStringTable {
    #[must_use]
    pub fn new(name: String, columns: usize, rows: usize, cells: Vec<String>) -> Self {
        Self {
            name,
            columns,
            rows,
            cells,
            col0_index: OnceLock::new(),
        }
    }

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
        if col == 0 && self.rows >= 16 && self.columns > 0 {
            let index = self.col0_index.get_or_init(|| {
                let mut map = HashMap::with_capacity(self.rows);
                for row in 0..self.rows {
                    let cell = self.cell(row as i32, 0).to_ascii_lowercase();
                    map.entry(cell).or_insert(row as i32);
                }
                map
            });
            if key.len() <= 96 && key.is_ascii() {
                let mut buf = [0u8; 96];
                for (dst, &b) in buf.iter_mut().zip(key.as_bytes()) {
                    *dst = b.to_ascii_lowercase();
                }
                let lowered = std::str::from_utf8(&buf[..key.len()]).ok()?;
                return index.get(lowered).copied();
            }
            return index.get(&key.to_ascii_lowercase()).copied();
        }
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
    Some(CapturedStringTable::new(name, columns, rows, cells))
}
