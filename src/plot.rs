//! Time-series charts of long-format data.
//!
//! For every long CSV we emit charts into `<plot-dir>/`:
//!
//! * `totals/<stem>.png|svg` — total population per year, one line per region.
//! * `groups/<stem>-gender-{F,M}.png|svg` — same by gender group.
//! * `groups/<stem>-age-{0-14,15-64,65}.png|svg` — summed age bands
//!   (0-14, 15-64, 65+), one line per region.
//!
//! Regions can number in the hundreds, so the legend is only drawn when the
//! series count is small enough to stay legible.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use csv::ReaderBuilder;
use plotters::prelude::*;

use crate::transform::{self, Rec};

const PALETTE: &[RGBColor] = &[
    RGBColor(13, 94, 175),
    RGBColor(227, 114, 34),
    RGBColor(46, 153, 87),
    RGBColor(192, 42, 92),
    RGBColor(118, 90, 168),
    RGBColor(181, 131, 40),
    RGBColor(56, 141, 144),
    RGBColor(211, 82, 74),
    RGBColor(120, 128, 39),
    RGBColor(139, 61, 72),
    RGBColor(38, 111, 61),
    RGBColor(161, 104, 146),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlotFormat {
    Svg,
    Png,
}

impl PlotFormat {
    pub fn parse(s: &str) -> Result<Self> {
        match s.to_ascii_lowercase().as_str() {
            "svg" => Ok(PlotFormat::Svg),
            "png" => Ok(PlotFormat::Png),
            other => Err(anyhow::anyhow!(
                "unknown plot format '{other}' (expected svg or png)"
            )),
        }
    }
    fn ext(self) -> &'static str {
        match self {
            PlotFormat::Svg => "svg",
            PlotFormat::Png => "png",
        }
    }
}

pub struct PlotSummary {
    pub long_files: usize,
    pub charts: usize,
}

/// Reads every `*.csv` in `long_dir` and writes charts under `plot_dir`.
pub fn generate_all(long_dir: &Path, plot_dir: &Path, format: PlotFormat) -> Result<PlotSummary> {
    let totals_dir = plot_dir.join("totals");
    let groups_dir = plot_dir.join("groups");
    fs::create_dir_all(&totals_dir)?;
    fs::create_dir_all(&groups_dir)?;

    let mut charts = 0usize;
    let mut long_files = 0usize;
    for entry in fs::read_dir(long_dir).with_context(|| format!("list {}", long_dir.display()))? {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("csv") {
            continue;
        }
        long_files += 1;
        let records = load_records(&path)?;
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("data")
            .to_string();
        let stem = stem.strip_suffix("-long").unwrap_or(&stem).trim();
        let region_type = records
            .first()
            .map(|r| r.region_type.clone())
            .unwrap_or_else(|| stem.to_string());

        // totals (Gender = T, official Total column)
        let totals = series_by(&records, "T", Some("Total"));
        charts += plot(
            &totals,
            &format!("{region_type} — total population, all ages"),
            &totals_dir.join(format!("{stem}.{}", format.ext())),
            format,
        )?;

        // gender groups (F, M)
        for gender in ["F", "M"] {
            let series = series_by(&records, gender, Some("Total"));
            charts += plot(
                &series,
                &format!("{region_type} — total population, gender {gender}"),
                &groups_dir.join(format!("{stem}-gender-{gender}.{}", format.ext())),
                format,
            )?;
        }

        // age bands (Gender = T, summed from single-age rows)
        for (band, series) in age_band_series(&records) {
            charts += plot(
                &series,
                &format!("{region_type} — population aged {band}, all genders"),
                &groups_dir.join(format!("{stem}-age-{}.{}", band_slug(band), format.ext())),
                format,
            )?;
        }
    }

    Ok(PlotSummary { long_files, charts })
}

/// Filter long records into `Region.Name -> (Year, Population)` series.
fn series_by(
    records: &[Rec],
    gender: &str,
    age: Option<&str>,
) -> BTreeMap<String, Vec<(i32, i64)>> {
    let mut out: BTreeMap<String, Vec<(i32, i64)>> = BTreeMap::new();
    for r in records {
        let age_ok = match age {
            Some(a) => r.age == a,
            None => true,
        };
        if r.gender == gender && age_ok {
            out.entry(r.region_name.clone())
                .or_default()
                .push((r.year, r.population));
        }
    }
    for v in out.values_mut() {
        v.sort_by_key(|p| p.0);
    }
    out
}

/// Sum single-age rows into three bands: {0-14, 15-64, 65+}.
fn age_band_series(records: &[Rec]) -> BTreeMap<&'static str, BTreeMap<String, Vec<(i32, i64)>>> {
    let mut acc: BTreeMap<&'static str, BTreeMap<String, BTreeMap<i32, i64>>> = BTreeMap::new();
    for r in records {
        if r.gender != "T" {
            continue;
        }
        let Some(age) = transform::age_to_int(&r.age) else {
            continue;
        };
        let band = transform::age_group(age);
        *acc.entry(band)
            .or_default()
            .entry(r.region_name.clone())
            .or_default()
            .entry(r.year)
            .or_default() += r.population;
    }
    acc.into_iter()
        .map(|(band, regions)| {
            let series = regions
                .into_iter()
                .map(|(name, years)| (name, years.into_iter().collect::<Vec<_>>()))
                .collect::<BTreeMap<_, _>>();
            (band, series)
        })
        .collect()
}

fn predict_range(
    series: &BTreeMap<String, Vec<(i32, i64)>>,
) -> (std::ops::Range<i32>, std::ops::Range<i64>) {
    let mut min_y = i32::MAX;
    let mut max_y = 0;
    let mut min_p = i64::MAX;
    let mut max_p = 0i64;
    for pts in series.values() {
        for (y, p) in pts {
            min_y = min_y.min(*y);
            max_y = max_y.max(*y);
            min_p = min_p.min(*p);
            max_p = max_p.max(*p);
        }
    }
    if min_p == i64::MAX {
        min_p = 0;
    }
    (
        min_y..(max_y + 1).max(min_y + 1),
        min_p.min(0)..max_p.max(0).max(1),
    )
}

fn plot(
    series: &BTreeMap<String, Vec<(i32, i64)>>,
    title: &str,
    path: &Path,
    format: PlotFormat,
) -> Result<usize> {
    if series.is_empty() {
        return Ok(0);
    }
    let result = match format {
        PlotFormat::Svg => render_series(
            series,
            title,
            SVGBackend::new(path, (1600, 900)).into_drawing_area(),
        ),
        PlotFormat::Png => render_series(
            series,
            title,
            BitMapBackend::new(path, (1600, 900)).into_drawing_area(),
        ),
    };
    result.map_err(|e| anyhow::anyhow!("render {}: {e}", format.ext()))
}

fn render_series<DB: DrawingBackend>(
    series: &BTreeMap<String, Vec<(i32, i64)>>,
    title: &str,
    root: DrawingArea<DB, plotters::coord::Shift>,
) -> Result<usize>
where
    <DB as DrawingBackend>::ErrorType: 'static,
{
    let (xrange, mut yrange) = predict_range(series);
    if yrange.end - yrange.start < 10 {
        yrange = 0..(yrange.end + 10);
    }

    root.fill(&WHITE)?;

    let mut chart = ChartBuilder::on(&root)
        .caption(title, ("sans-serif", 26))
        .margin(20)
        .x_label_area_size(44)
        .y_label_area_size(64)
        .build_cartesian_2d(xrange.clone(), yrange)?;

    chart
        .configure_mesh()
        .x_desc("Year")
        .y_desc("Population")
        .axis_desc_style(("sans-serif", 18))
        .label_style(("sans-serif", 13))
        .light_line_style(WHITE.mix(0.6))
        .draw()?;

    let n = series.len();
    let show_legend = n <= 40;
    for (i, (name, pts)) in series.iter().enumerate() {
        let color = PALETTE[i % PALETTE.len()];
        let spec = LineSeries::new(pts.iter().map(|(y, p)| (*y, *p)), color.stroke_width(1));
        let drawn = chart.draw_series(spec)?;
        if show_legend {
            let mut s = drawn;
            s = s.label(name);
            s = s.legend(move |(x, y)| PathElement::new(vec![(x, y), (x + 20, y)], color));
            let _ = s;
        }
    }

    if show_legend {
        chart
            .configure_series_labels()
            .background_style(WHITE.mix(0.75))
            .border_style(&BLACK.mix(0.4))
            .label_font(("sans-serif", 11))
            .position(SeriesLabelPosition::UpperLeft)
            .draw()?;
    } else if n > 0 {
        root.draw(&Text::new(
            format!("{n} regions (legend omitted)"),
            (20, 20),
            ("sans-serif", 16).into_font(),
        ))?;
    }

    root.present()?;
    Ok(1)
}

fn load_records(path: &Path) -> Result<Vec<Rec>> {
    let file = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut reader = ReaderBuilder::new().trim(csv::Trim::All).from_reader(file);
    let mut out = Vec::new();
    for rec in reader.records() {
        let rec = rec.context("read long record")?;
        let year = rec[3].parse::<i32>().context("parse long Year")?;
        let population = rec[7].parse::<i64>().context("parse long Population")?;
        out.push(Rec {
            region: rec[0].to_string(),
            region_name: rec[1].to_string(),
            region_type: rec[2].to_string(),
            year,
            kind: rec[4].to_string(),
            gender: rec[5].to_string(),
            age: rec[6].to_string(),
            population,
        });
    }
    Ok(out)
}

/// Filesystem-safe slug for an age band label (`65+` -> `65plus`).
pub fn band_slug(band: &str) -> String {
    match band {
        "65+" => "65plus".to_string(),
        other => other.replace('+', "plus"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a totals series for tests.
    pub fn all_series(records: &[Rec]) -> BTreeMap<String, Vec<(i32, i64)>> {
        super::series_by(records, "T", Some("Total"))
    }

    fn rec(name: &str, year: i32, gender: &str, age: i32) -> Rec {
        Rec {
            region: "0".into(),
            region_name: name.into(),
            region_type: "X".into(),
            year,
            kind: "Estimate".into(),
            gender: gender.into(),
            age: age.to_string(),
            population: 10,
        }
    }

    #[test]
    fn age_bands_split_records() {
        let records = vec![
            rec("A", 2000, "T", 5),
            rec("A", 2000, "T", 20),
            rec("A", 2000, "T", 70),
        ];
        let bands = age_band_series(&records);
        assert!(bands.contains_key("0-14"));
        assert!(bands.contains_key("15-64"));
        assert!(bands.contains_key("65+"));
        assert_eq!(bands["0-14"]["A"][0].1, 10);
        assert_eq!(bands["15-64"]["A"][0].1, 10);
        assert_eq!(bands["65+"]["A"][0].1, 10);
    }

    #[test]
    fn format_parsing() {
        assert_eq!(PlotFormat::parse("svg").unwrap(), PlotFormat::Svg);
        assert_eq!(PlotFormat::parse("PNG").unwrap(), PlotFormat::Png);
        assert!(PlotFormat::parse("jpg").is_err());
    }

    #[test]
    fn totals_series_uses_t_gender_and_total_age() {
        let records = vec![
            Rec {
                region: "0".into(),
                region_name: "BC".into(),
                region_type: "X".into(),
                year: 2000,
                kind: "Estimate".into(),
                gender: "T".into(),
                age: "Total".into(),
                population: 999,
            },
            rec("BC", 2000, "F", 5),
        ];
        let s = all_series(&records);
        assert_eq!(s["BC"][0].1, 999);
    }
}
