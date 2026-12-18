//! Port of `frontend/src/lib/browse/sortFiles.ts`.

use std::cmp::Ordering;

use crate::api::FileInfo;

/// Serialised with the settings file's labels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SortField {
    Name,
    Type,
    Size,
    #[serde(rename = "Date modified")]
    Modified,
}

impl SortField {
    /// The table column that shows this order.
    pub fn column(self) -> crate::components::Column {
        use crate::components::Column;
        match self {
            Self::Name => Column::Name,
            Self::Type => Column::Type,
            Self::Size => Column::Size,
            Self::Modified => Column::Modified,
        }
    }

    /// The order a folder column stands for; Trash's own columns and the share columns have none.
    pub fn of_column(column: crate::components::Column) -> Option<Self> {
        use crate::components::Column;
        match column {
            Column::Name => Some(Self::Name),
            Column::Type => Some(Self::Type),
            Column::Size => Some(Self::Size),
            Column::Modified => Some(Self::Modified),
            Column::Location | Column::Deleted | Column::Shared | Column::Expiry => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SortDir {
    #[serde(rename = "Ascending")]
    Asc,
    #[serde(rename = "Descending")]
    Desc,
}

impl SortField {
    /// `SORT_BY_OPTIONS` in `settings/options.ts`.
    pub const OPTIONS: [(Self, &'static str); 4] =
        [(Self::Name, "Name"), (Self::Size, "Size"), (Self::Modified, "Date modified"), (Self::Type, "Type")];
}

impl SortDir {
    pub const OPTIONS: [(Self, &'static str); 2] = [(Self::Asc, "Ascending"), (Self::Desc, "Descending")];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Sort {
    pub field: SortField,
    pub dir: SortDir,
}

/// `DEFAULT_SORT_BY` and `DEFAULT_SORT_DIR`: newest first.
impl Default for Sort {
    fn default() -> Self {
        Self {
            field: SortField::Modified,
            dir: SortDir::Desc,
        }
    }
}

impl Sort {
    /// Clicking the sorted column flips it; another column starts ascending.
    pub fn toggled(self, field: SortField) -> Self {
        match (self.field == field, self.dir) {
            (true, SortDir::Asc) => Self {
                field,
                dir: SortDir::Desc,
            },
            _ => Self {
                field,
                dir: SortDir::Asc,
            },
        }
    }
}

/// Folders lead every sort. Size, date and type sort by the displayed column,
/// breaking ties by ascending natural name. Paths break remaining ties.
pub fn sort_files(items: &mut Vec<FileInfo>, sort: Sort) {
    if items.len() <= 1 {
        return;
    }
    // Partition folders before files once in O(N) instead of branching on `is_dir` in every compare.
    let mut split = 0usize;
    for i in 0..items.len() {
        if items[i].is_dir {
            items.swap(split, i);
            split += 1;
        }
    }
    let desc = sort.dir == SortDir::Desc;
    sort_partition(&mut items[..split], sort.field, desc, true);
    sort_partition(&mut items[split..], sort.field, desc, false);
}

/// Encodes `text` into a byte key whose lexicographical order matches `natural_cmp`
/// up to exact string tie-breaking (`left.cmp(right)`).
fn encode_natural_key(text: &str, out: &mut Vec<u8>) {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let mut sig = start;
            while sig < i && bytes[sig] == b'0' {
                sig += 1;
            }
            let len = i - sig;
            // Sentinel `b'0'` keeps digit runs ordered after <'0' punctuation and before >'9' bytes.
            out.push(b'0');
            if len < 255 {
                out.push(len as u8);
            } else {
                out.push(255);
                out.extend_from_slice(&(len as u32).to_be_bytes());
            }
            out.extend_from_slice(&bytes[sig..i]);
        } else if b.is_ascii() {
            out.push(b.to_ascii_lowercase());
            i += 1;
        } else {
            let ch = text[i..].chars().next().unwrap();
            let mut tmp = [0u8; 4];
            for lc in ch.to_lowercase() {
                out.extend_from_slice(lc.encode_utf8(&mut tmp).as_bytes());
            }
            i += ch.len_utf8();
        }
    }
}

fn apply_permutation(slice: &mut [FileInfo], perm: &mut [u32]) {
    for i in 0..perm.len() {
        let mut current = i;
        while perm[current] as usize != i {
            let next = perm[current] as usize;
            slice.swap(current, next);
            perm[current] = current as u32;
            current = next;
        }
        perm[current] = current as u32;
    }
}

fn sort_partition(slice: &mut [FileInfo], field: SortField, desc: bool, is_dir: bool) {
    let n = slice.len();
    if n <= 1 {
        return;
    }
    let directed = |ord: Ordering| if desc { ord.reverse() } else { ord };
    match field {
        SortField::Name => {
            let mut arena = Vec::with_capacity(n * 24);
            let mut spans: Vec<(u32, u32, u32)> = Vec::with_capacity(n);
            for (idx, item) in slice.iter().enumerate() {
                let start = arena.len() as u32;
                encode_natural_key(&item.name, &mut arena);
                let end = arena.len() as u32;
                spans.push((start, end, idx as u32));
            }
            spans.sort_unstable_by(|&(sa, ea, ia), &(sb, eb, ib)| {
                let ord = arena[sa as usize..ea as usize]
                    .cmp(&arena[sb as usize..eb as usize])
                    .then_with(|| slice[ia as usize].name.cmp(&slice[ib as usize].name));
                directed(ord)
                    .then_with(|| natural_cmp(&slice[ia as usize].path, &slice[ib as usize].path))
            });
            let mut perm: Vec<u32> = spans.into_iter().map(|(_, _, idx)| idx).collect();
            apply_permutation(slice, &mut perm);
        }
        SortField::Size => {
            let mut keys: Vec<(u64, u32)> = slice
                .iter()
                .enumerate()
                .map(|(i, item)| (item.size, i as u32))
                .collect();
            keys.sort_unstable_by(|&(sa, ia), &(sb, ib)| {
                directed(sa.cmp(&sb))
                    .then_with(|| natural_cmp(&slice[ia as usize].name, &slice[ib as usize].name))
                    .then_with(|| natural_cmp(&slice[ia as usize].path, &slice[ib as usize].path))
            });
            let mut perm: Vec<u32> = keys.into_iter().map(|(_, idx)| idx).collect();
            apply_permutation(slice, &mut perm);
        }
        SortField::Modified => {
            let mut keys: Vec<(i64, u32)> = slice
                .iter()
                .enumerate()
                .map(|(i, item)| (item.mod_time.unwrap_or(0), i as u32))
                .collect();
            keys.sort_unstable_by(|&(ma, ia), &(mb, ib)| {
                directed(ma.cmp(&mb))
                    .then_with(|| natural_cmp(&slice[ia as usize].name, &slice[ib as usize].name))
                    .then_with(|| natural_cmp(&slice[ia as usize].path, &slice[ib as usize].path))
            });
            let mut perm: Vec<u32> = keys.into_iter().map(|(_, idx)| idx).collect();
            apply_permutation(slice, &mut perm);
        }
        SortField::Type => {
            if is_dir {
                // Folders all share empty type description; ties break by ascending natural name.
                sort_partition(slice, SortField::Name, false, true);
                return;
            }
            let mut arena = Vec::with_capacity(n * 32);
            let mut entries: Vec<(u32, u32, u32, u32, u32)> = Vec::with_capacity(n);
            for (idx, item) in slice.iter().enumerate() {
                let kind = crate::format::type_description(&item.name);
                let ks = arena.len() as u32;
                encode_natural_key(&kind, &mut arena);
                let ke = arena.len() as u32;
                let ns = arena.len() as u32;
                encode_natural_key(&item.name, &mut arena);
                let ne = arena.len() as u32;
                entries.push((ks, ke, ns, ne, idx as u32));
            }
            entries.sort_unstable_by(|&(ksa, kea, nsa, nea, ia), &(ksb, keb, nsb, neb, ib)| {
                let kind_ord = arena[ksa as usize..kea as usize]
                    .cmp(&arena[ksb as usize..keb as usize]);
                directed(kind_ord)
                    .then_with(|| arena[nsa as usize..nea as usize].cmp(&arena[nsb as usize..neb as usize]))
                    .then_with(|| slice[ia as usize].name.cmp(&slice[ib as usize].name))
                    .then_with(|| natural_cmp(&slice[ia as usize].path, &slice[ib as usize].path))
            });
            let mut perm: Vec<u32> = entries.into_iter().map(|(_, _, _, _, idx)| idx).collect();
            apply_permutation(slice, &mut perm);
        }
    }
}

/// Approximates `Intl.Collator(undefined, { numeric: true })`: case-insensitive, digit runs by value.
pub fn natural_cmp(left: &str, right: &str) -> Ordering {
    let (a, b) = (left.as_bytes(), right.as_bytes());
    let (mut i, mut j) = (0, 0);
    loop {
        match (a.get(i).copied(), b.get(j).copied()) {
            (None, None) => return left.cmp(right),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let run = |bytes: &[u8], start: usize| {
                    let end = start + bytes[start..].iter().take_while(|byte| byte.is_ascii_digit()).count();
                    let zeros = bytes[start..end].iter().take_while(|byte| **byte == b'0').count();
                    (start + zeros, end)
                };
                let ((sa, ea), (sb, eb)) = (run(a, i), run(b, j));
                let ordering = (ea - sa).cmp(&(eb - sb)).then_with(|| a[sa..ea].cmp(&b[sb..eb]));
                if ordering != Ordering::Equal {
                    return ordering;
                }
                (i, j) = (ea, eb);
            }
            (Some(x), Some(y)) if x.is_ascii() && y.is_ascii() => {
                let ordering = x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase());
                if ordering != Ordering::Equal {
                    return ordering;
                }
                (i, j) = (i + 1, j + 1);
            }
            _ => {
                // Both indices sit on char boundaries: digits and ASCII advance one byte.
                let (x, y) = (left[i..].chars().next(), right[j..].chars().next());
                let (Some(x), Some(y)) = (x, y) else { return left.cmp(right) };
                let ordering = x.to_lowercase().cmp(y.to_lowercase());
                if ordering != Ordering::Equal {
                    return ordering;
                }
                (i, j) = (i + x.len_utf8(), j + y.len_utf8());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, is_dir: bool, size: u64) -> FileInfo {
        FileInfo {
            name: name.into(),
            path: name.into(),
            size,
            is_dir,
            hidden: false,
            mod_time: None,
        }
    }

    fn name_asc() -> Sort {
        Sort { field: SortField::Name, dir: SortDir::Asc }
    }

    fn names(items: &[FileInfo]) -> Vec<&str> {
        items.iter().map(|item| item.name.as_str()).collect()
    }

    #[test]
    fn folders_lead_and_numbers_compare_by_value() {
        let mut items = vec![
            file("b10.txt", false, 1),
            file(".hidden", true, 0),
            file("b2.txt", false, 5),
            file("Zeta", true, 0),
            file("alpha", true, 0),
        ];
        sort_files(&mut items, name_asc());
        assert_eq!(names(&items), [".hidden", "alpha", "Zeta", "b2.txt", "b10.txt"]);
    }

    #[test]
    fn folders_lead_descending_sorts_and_ties_stay_ascending() {
        let mut items = vec![file("b", false, 5), file("a", false, 5), file("dir", true, 0), file("c", false, 9)];
        sort_files(&mut items, Sort { field: SortField::Size, dir: SortDir::Desc });
        assert_eq!(names(&items), ["dir", "c", "a", "b"]);
    }

    #[test]
    fn type_groups_displayed_kinds_and_keeps_folders_first() {
        let mut items = vec![
            file("d.pdf", false, 0),
            file("c.txt", false, 0),
            file("b.pdf", false, 0),
            file("a.TXT", false, 0),
            file("z.txt", true, 0),
        ];
        sort_files(&mut items, Sort { field: SortField::Type, dir: SortDir::Asc });
        assert_eq!(names(&items), ["z.txt", "b.pdf", "d.pdf", "a.TXT", "c.txt"]);
        sort_files(&mut items, Sort { field: SortField::Type, dir: SortDir::Desc });
        assert_eq!(names(&items), ["z.txt", "a.TXT", "c.txt", "b.pdf", "d.pdf"]);
    }

    #[test]
    fn encoded_natural_key_matches_natural_cmp_across_edge_cases() {
        let samples = [
            "", "0", "00", "1", "01", "2", "10", "100", "a", "A", "a0", "a00", "a1", "a01", "a2",
            "a10", "a-1", "a_1", "a!1", "1-2", "10", "1!", "1a", "9", ":", "é", "É", "file99.txt",
            "file100.txt", ".hidden", "Zeta", "alpha",
        ];
        let mut ka = Vec::new();
        let mut kb = Vec::new();
        for &a in &samples {
            for &b in &samples {
                ka.clear();
                kb.clear();
                encode_natural_key(a, &mut ka);
                encode_natural_key(b, &mut kb);
                let fast = ka.cmp(&kb).then_with(|| a.cmp(b));
                assert_eq!(fast, natural_cmp(a, b), "mismatch on ({a:?}, {b:?})");
            }
        }
    }
}

