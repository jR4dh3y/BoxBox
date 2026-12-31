//! The rows a Tracker endpoint writes into the pipe its `Query` method is
//! given, as tinysparql's bus cursor reads them (`tracker-bus-cursor.c`):
//! per row, in host byte order, the column count, each column's value type,
//! each column's end offset, then the values, each ending in a zero byte.
//! A zero column count, or the end of the stream, ends the rows.

/// A row past this is refused, as the stream is not ours.
const MAX_ROW: usize = 64 << 20;

/// `TRACKER_SPARQL_VALUE_TYPE_UNBOUND`: the variable has no value here.
const UNBOUND: i32 = 0;

/// The values of one row; `None` where a variable is unbound.
pub type Row = Vec<Option<String>>;

/// Splits `stream` into rows of `columns` values. A row with another count
/// of columns, or one that runs past the stream, ends it with an error.
pub fn rows(stream: &[u8], columns: usize) -> Result<Vec<Row>, String> {
    let mut rows = Vec::new();
    let mut at = 0;
    let read_i32 = |at: &mut usize| -> Option<i32> {
        let bytes: [u8; 4] = stream.get(*at..*at + 4)?.try_into().ok()?;
        *at += 4;
        Some(i32::from_ne_bytes(bytes))
    };
    loop {
        let Some(count) = read_i32(&mut at) else { return Ok(rows) };
        if count == 0 {
            return Ok(rows);
        }
        let count = usize::try_from(count).map_err(|_| "a negative column count".to_string())?;
        if count != columns {
            return Err(format!("a row of {count} columns where {columns} were asked for"));
        }
        let mut types = Vec::with_capacity(count);
        for _ in 0..count {
            types.push(read_i32(&mut at).ok_or("the row ends in its types")?);
        }
        let mut ends = Vec::with_capacity(count);
        for index in 0..count {
            let end = read_i32(&mut at).ok_or("the row ends in its offsets")?;
            let end = usize::try_from(end).map_err(|_| "a negative offset".to_string())?;
            if end > MAX_ROW || (index > 0 && end <= ends[index - 1]) {
                return Err("corrupt offsets".into());
            }
            ends.push(end);
        }
        let size = ends.last().map_or(0, |end| end + 1);
        let data = stream.get(at..at + size).ok_or("the row ends in its values")?;
        at += size;
        let row = (0..count)
            .map(|index| {
                if types[index] == UNBOUND {
                    return None;
                }
                let start = if index == 0 { 0 } else { ends[index - 1] + 1 };
                let value = &data[start..ends[index]];
                // A language tag follows the text after a zero byte.
                let text = value.split(|byte| *byte == 0).next().unwrap_or_default();
                Some(String::from_utf8_lossy(text).into_owned())
            })
            .collect();
        rows.push(row);
    }
}

#[cfg(test)]
pub(super) fn encode(rows: &[Vec<Option<&str>>]) -> Vec<u8> {
    let mut stream = Vec::new();
    for row in rows {
        stream.extend_from_slice(&(row.len() as i32).to_ne_bytes());
        for value in row {
            stream.extend_from_slice(&(if value.is_some() { 2i32 } else { 0 }).to_ne_bytes());
        }
        let mut data = Vec::new();
        let mut ends = Vec::new();
        for value in row {
            data.extend_from_slice(value.unwrap_or_default().as_bytes());
            ends.push(data.len() as i32);
            data.push(0);
        }
        for end in ends {
            stream.extend_from_slice(&end.to_ne_bytes());
        }
        stream.extend_from_slice(&data);
    }
    stream.extend_from_slice(&0i32.to_ne_bytes());
    stream
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_read_back_with_unbound_values() {
        let stream = encode(&[vec![Some("file:///a"), None, Some("tram")], vec![Some("file:///b"), Some("2026"), Some("")]]);
        let rows = rows(&stream, 3).unwrap();
        assert_eq!(rows[0], [Some("file:///a".to_string()), None, Some("tram".to_string())]);
        assert_eq!(rows[1][1].as_deref(), Some("2026"));
        assert_eq!(rows[1][2].as_deref(), Some(""));
    }

    #[test]
    fn the_end_of_the_stream_ends_the_rows() {
        let mut stream = encode(&[vec![Some("x")]]);
        stream.truncate(stream.len() - 4);
        assert_eq!(rows(&stream, 1).unwrap().len(), 1);
        assert!(rows(&[], 1).unwrap().is_empty());
    }

    #[test]
    fn a_broken_stream_is_refused() {
        let stream = encode(&[vec![Some("x"), Some("y")]]);
        assert!(rows(&stream, 3).is_err(), "another column count");
        assert!(rows(&stream[..stream.len() - 7], 2).is_err(), "cut inside the values");
        let mut backwards = encode(&[vec![Some("abc"), Some("d")]]);
        // The second offset before the first.
        let second = 4 + 8 + 4;
        backwards[second..second + 4].copy_from_slice(&1i32.to_ne_bytes());
        assert!(rows(&backwards, 2).is_err());
    }
}
