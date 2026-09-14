# BC Sub-Provincial Population Estimates and Projections

Rust tooling for the BC Data Catalog dataset
[`bc-sub-provincial-population-estimates-and-projections`](https://catalogue.data.gov.bc.ca/dataset/bc-sub-provincial-population-estimates-and-projections):

- **Pull** all 11 data resources from the catalogue.
- **Version** them locally, since the catalogue itself does not version resources.
- **Reshape** the wide CSVs (one column per single year of age) into long format.
- **Plot** time series of totals and population groups.

Source data licence: [Open Government Licence – British Columbia](https://www2.gov.bc.ca/gov/content?id=A519A56BC2BF44E4A008B33FCF527F61).

## Pipeline

```sh
cargo run --release -- pipeline            # data-dir defaults to ./data, charts as SVG
cargo run --release -- pipeline --format png
cargo run --release -- pull --data-dir /somewhere/else
```

Subcommands (each can be run alone; `pipeline` chains them):

| Command | Effect |
|---|---|
| `pull` | Download all CSVs into `data/raw/`; create a new snapshot in `data/versions/` only when content changed; write `data/manifest.json`. |
| `long` | Melt every wide CSV in `data/raw/` into `data/long/*-long.csv`. |
| `plot` | Render charts into `data/plots/{totals,groups}/` as SVG (or PNG with `--format png`). |
| `pipeline` | `pull` → `long` → `plot`. |

## Data layout

```
data/
  raw/            latest download;  one CSV per catalogue resource + docs/
  versions/       0001-2026-09-14-a8a78dac/  immutable copies of raw CSVs per content change
  long/           wide->long reshaped CSVs (Age, Population columns)
  plots/          totals + groups charts (SVG/PNG)
  manifest.json   per-resource SHA-256s + version history
```

Raw schema (identical across all 11 files):

```
Region, Region.Name, Region.Type, Year, Type, Gender, Total, 0, 1, ..., 90+
```

- `Type` is `Estimate` or `Projection`; `Gender` is `F`/`M`/`T`.
- Years run 1971/1976–2046 depending on the geography.
- "Wide" = age is encoded as columns; `long` pivots them into `Age` / `Population`
  and keeps the official `Total` as an `Age = "Total"` row.

## Versioning

The first `pull` records SHA-256 per resource and writes snapshot `0001-…`.
Later pulls compare hashes and only add a `versions/` snapshot when something
changed (`manifest.json` keeps the full history). Re-running `pull` when nothing
changed is a no-op for versioning but still refreshes `data/raw/`.

## Charts

For each resource, `plot` writes:

- `totals/<resource>.svg` — total population per year, one line per region.
- `groups/<resource>-gender-{F,M}.svg` — totals restricted to a gender.
- `groups/<resource>-age-{0-14,15-64,65plus}.svg` — age-band sums from long data.

Regions can number in the hundreds (e.g. 199 school trustee electoral areas), so
the legend is only drawn when ≤ 40 series fit legibly.

## systemd automation

`scripts/setup-systemd.sh` installs a **user** unit (`bc-pop-pull.service` +
`.timer`) under `~/.config/systemd/user/` that runs `bc-pop pipeline` daily at
03:00, building the release binary on first install. Points at the repo's
`target/release/bc-pop` and `data/`.

```sh
./scripts/setup-systemd.sh     # install + enable + start daily timer
systemctl --user start bc-pop-pull.service   # run once now
./scripts/shutdown-systemd.sh  # stop, disable, remove units
```

Notes:

- User units do not run when no user is logged in unless linger is enabled:
  `loginctl enable-linger $(whoami)`.
- `logs: journalctl --user -u bc-pop-pull.service`.
- Override chart format via `BC_POP_PLOT_FORMAT=png ./scripts/setup-systemd.sh`.

## Development

```sh
cargo build          # check
cargo test           # unit tests (no network)
cargo fmt --check    # formatting
```

`data/` is gitignored (≈ 860 MB after a full run, most of it the long CSVs);
outputs are reproducible via `pipeline`.