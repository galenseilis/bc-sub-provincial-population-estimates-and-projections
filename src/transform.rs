//! Wide -> long transform.
//!
//! Catalogue files are "wide": age is a set of columns (`0`, `1`, ..., `90+`)
//! alongside a `Total`. `melt` pivots those age columns into an `Age`/`Population`
//! pair, emitting one row per (region, year, type, gender, age) and preserving the
//! official `Total` as an `Age = "Total"` row.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{bail, Context, Result};
use csv::{ReaderBuilder, StringRecord, Writer};

pub const LONG_HEADER: &[&str] = &[
    "Region",
    "Region.Name",
    "Region.Type",
    "Year",
    "Type",
    "Gender",
    "Age",
    "Population",
];

/// The `90+` bucket column name as used by the catalogue.
pub const AGE_90_PLUS: &str = "90+";
/// Pseudo-age used for the official total row in long output.
pub const AGE_TOTAL: &str = "Total";

/// A single long-format record.
#[derive(Debug, Clone)]
pub struct Rec {
    /// Catalogue region code (kept for joining/reporting even when not plotted).
    #[allow(dead_code)]
    pub region: String,
    pub region_name: String,
    pub region_type: String,
    pub year: i32,
    /// `Estimate` or `Projection` (currently unused by the plotting code).
    #[allow(dead_code)]
    pub kind: String,
    pub gender: String,
    pub age: String,
    pub population: i64,
}

pub fn wide_columns(headers: &StringRecord) -> Result<(usize, BTreeMap<usize, String>)> {
    // Wide age columns are everything after `Total`.
    let Some(total_index) = headers.iter().position(|h| h == "Total") else {
        bail!("wide CSV header has no Total column");
    };
    let mut ages = BTreeMap::new();
    for (i, h) in headers.iter().enumerate().skip(total_index + 1) {
        if h.is_empty() {
            continue;
        }
        ages.insert(i, h.to_string());
    }
    Ok((total_index, ages))
}

/// Melt one wide CSV (`src`) into long form and write it to `dst`.
/// Returns the number of long rows written.
pub fn melt(src: &Path, dst: &Path) -> Result<u64> {
    let file = std::fs::File::open(src).with_context(|| format!("open {}", src.display()))?;
    let mut reader = ReaderBuilder::new()
        .flexible(false)
        .trim(csv::Trim::All)
        .from_reader(file);
    let headers = reader.headers().context("read headers")?.clone();

    let (total_index, ages) =
        wide_columns(&headers).with_context(|| format!("inspect {}", src.display()))?;
    if ages.is_empty() {
        bail!("{}: no age columns found after Total", src.display());
    }

    let out = std::fs::File::create(dst).with_context(|| format!("create {}", dst.display()))?;
    let mut writer = Writer::from_writer(out);
    writer.write_record(LONG_HEADER)?;

    let mut count: u64 = 0;
    for rec in reader.records() {
        let rec = rec.context("read record")?;
        let region = &rec[0];
        let region_name = &rec[1];
        let region_type = &rec[2];
        let year = rec[3].parse::<i32>().context("parse Year")?;
        let kind = &rec[4];
        let gender = &rec[5];
        let total = rec[total_index].trim();

        write_row(
            &mut writer,
            region,
            region_name,
            region_type,
            year,
            kind,
            gender,
            AGE_TOTAL,
            total,
        )?;
        count += 1;

        for (idx, age) in &ages {
            let v = rec[*idx].trim();
            // Catalogue cells can be empty where a region doesn't reach an age.
            let v = if v.is_empty() { "0" } else { v };
            write_row(
                &mut writer,
                region,
                region_name,
                region_type,
                year,
                kind,
                gender,
                age,
                v,
            )?;
            count += 1;
        }
    }
    writer.flush()?;
    Ok(count)
}

fn write_row(
    writer: &mut Writer<std::fs::File>,
    region: &str,
    region_name: &str,
    region_type: &str,
    year: i32,
    kind: &str,
    gender: &str,
    age: &str,
    value: &str,
) -> Result<()> {
    writer.write_record(&[
        region,
        region_name,
        region_type,
        &year.to_string(),
        kind,
        gender,
        age,
        value,
    ])?;
    Ok(())
}

/// Parse an age column label into an integer bucket lower bound; `90+` -> 90.
pub fn age_to_int(age: &str) -> Option<i32> {
    if age == AGE_90_PLUS {
        return Some(90);
    }
    if age == AGE_TOTAL {
        return None;
    }
    age.parse::<i32>().ok()
}

/// Human-readable age-group key for a parsed age.
pub fn age_group(age: i32) -> &'static str {
    match age {
        0..=14 => "0-14",
        15..=64 => "15-64",
        _ => "65+",
    }
}

// -- tests ----------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn melds_wide_to_long() {
        let src = tempfile_like("wide");
        let dst = tempfile_like("long");
        let wide = [
            "Region,Region.Name,Region.Type,Year,Type,Gender,Total,0,90+",
            "0,British Columbia,Health Authority,1976,Estimate,F,10,4,6",
            "1,Interior,Health Authority,1976,Estimate,M,20,9,11",
        ]
        .join("\n");
        std::fs::write(&src, wide).unwrap();
        let count = melt(&src, &dst).unwrap();
        assert_eq!(count, 6);

        let out = std::fs::read_to_string(&dst).unwrap();
        assert!(out.contains("\n0,British Columbia,Health Authority,1976,Estimate,F,Total,10\n"));
        assert!(out.contains("\n0,British Columbia,Health Authority,1976,Estimate,F,0,4\n"));
        assert!(out.contains("\n0,British Columbia,Health Authority,1976,Estimate,F,90+,6\n"));
    }

    #[test]
    fn missing_total_column_is_an_error_not_a_panic() {
        let src = tempfile_like("wide-no-total");
        let dst = tempfile_like("long-no-total");
        let wide = [
            "Region,Region.Name,Region.Type,Year,Type,Gender,0,90+",
            "0,British Columbia,Health Authority,1976,Estimate,F,4,6",
        ]
        .join("\n");
        std::fs::write(&src, wide).unwrap();

        let err = melt(&src, &dst).expect_err("missing Total should be an error");
        let message = format!("{err:#}");
        assert!(
            message.contains("Total column"),
            "unexpected error: {message}"
        );
        assert!(
            message.contains(&src.display().to_string()),
            "error should name the source: {message}"
        );
    }

    #[test]
    fn wide_columns_reports_missing_total() {
        let headers = StringRecord::from(vec!["Region", "0", "90+"]);
        assert!(wide_columns(&headers).is_err());
    }

    #[test]
    fn age_parsing() {
        assert_eq!(age_to_int("90+"), Some(90));
        assert_eq!(age_to_int("0"), Some(0));
        assert_eq!(age_to_int(AGE_TOTAL), None);
        assert_eq!(age_group(3), "0-14");
        assert_eq!(age_group(30), "15-64");
        assert_eq!(age_group(90), "65+");
    }

    fn tempfile_like(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("bc-pop-{}-{}.csv", name, std::process::id()))
    }
}
