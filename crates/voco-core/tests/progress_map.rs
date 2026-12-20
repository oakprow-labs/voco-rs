//! Keeps the progress pictures in docs/progress/, the score in
//! docs/PROGRESS.md and the README's status table in step with the feature
//! table in docs/PROGRESS.md.
//!
//! The table is the only place a state is written. The treemap, the score
//! badge, the score and each area's word are worked out from it here. To
//! rewrite the pictures after changing the table, run this file's tests with
//! `VOCO_UPDATE_PROGRESS=1`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fmt::Write as _;
use std::path::PathBuf;

const SCORE_PREFIX: &str = "Overall score: ";
const MAP_DARK: &str = "docs/progress/map-dark.svg";
const MAP_LIGHT: &str = "docs/progress/map-light.svg";
const BADGE: &str = "docs/progress/score.svg";
const UPDATE: &str = "VOCO_UPDATE_PROGRESS";

const WIDTH: f64 = 900.0;
const HEIGHT: f64 = 540.0;
const LEGEND: f64 = 30.0;
const HEADER: f64 = 18.0;

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Verified,
    PeerChecked,
    Unchecked,
    Partial,
    Broken,
    Missing,
}

const STATES: [State; 6] = [
    State::Verified,
    State::PeerChecked,
    State::Unchecked,
    State::Partial,
    State::Broken,
    State::Missing,
];

impl State {
    fn parse(word: &str) -> Option<Self> {
        STATES.into_iter().find(|s| s.word() == word)
    }

    fn word(self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::PeerChecked => "peer-checked",
            Self::Unchecked => "unchecked",
            Self::Partial => "partial",
            Self::Broken => "broken",
            Self::Missing => "missing",
        }
    }

    fn colour(self, theme: Theme) -> &'static str {
        match (self, theme) {
            (Self::Verified, _) => "#1f8a3b",
            (Self::PeerChecked, Theme::Dark) => "#4aa862",
            (Self::PeerChecked, Theme::Light) => "#62bd78",
            (Self::Unchecked, Theme::Dark) => "#7fc98f",
            (Self::Unchecked, Theme::Light) => "#a8dcb3",
            (Self::Partial, _) => "#e3892b",
            (Self::Broken, _) => "#cf3a35",
            (Self::Missing, Theme::Dark) => "#565d66",
            (Self::Missing, Theme::Light) => "#c4c9cf",
        }
    }

    fn weight_in_quarters(self) -> u32 {
        match self {
            Self::Verified => 4,
            Self::PeerChecked => 3,
            Self::Unchecked => 2,
            Self::Partial => 1,
            Self::Broken | Self::Missing => 0,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Theme {
    Dark,
    Light,
}

impl Theme {
    fn background(self) -> &'static str {
        match self {
            Self::Dark => "#0d1117",
            Self::Light => "#ffffff",
        }
    }

    fn text(self) -> &'static str {
        match self {
            Self::Dark => "#e6edf3",
            Self::Light => "#1f2328",
        }
    }
}

struct Feature {
    area: String,
    name: String,
    state: State,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

fn repo_path(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

fn repo_file(path: &str) -> String {
    let full = repo_path(path);
    std::fs::read_to_string(&full)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", full.display()))
        .replace("\r\n", "\n")
}

/// Rows of the table under `## Features`: `| Area | Feature | Plan | State | Evidence |`.
fn features(progress: &str) -> Result<Vec<Feature>, String> {
    let progress = format!("\n{progress}");
    let section = progress
        .split("\n## Features\n")
        .nth(1)
        .ok_or("no `## Features` section")?;
    let section = section.split("\n## ").next().unwrap_or(section);
    let mut rows = Vec::new();
    for line in section.lines().filter(|l| l.starts_with('|')).skip(2) {
        let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
        if cells.len() != 5 {
            return Err(format!("row does not have 5 cells: {line}"));
        }
        let state = State::parse(cells[3])
            .ok_or_else(|| format!("unknown state `{}` in: {line}", cells[3]))?;
        rows.push(Feature {
            area: cells[0].to_string(),
            name: cells[1].to_string(),
            state,
        });
    }
    if rows.is_empty() {
        return Err("the feature table has no rows".into());
    }
    Ok(rows)
}

/// Each area's features, in table order.
fn areas(features: &[Feature]) -> Vec<(&str, Vec<&Feature>)> {
    let mut areas: Vec<(&str, Vec<&Feature>)> = Vec::new();
    for f in features {
        match areas.iter_mut().find(|(a, _)| *a == f.area) {
            Some((_, list)) => list.push(f),
            None => areas.push((&f.area, vec![f])),
        }
    }
    areas
}

/// An area's weight in quarters, and its number of features.
fn tally(list: &[&Feature]) -> (u32, u32) {
    let got = list.iter().map(|f| f.state.weight_in_quarters()).sum();
    (got, list.len() as u32)
}

/// An area's score as a percent, rounded half up.
fn percent(got: u32, count: u32) -> u32 {
    let most = 4 * count;
    (200 * got + most) / (2 * most)
}

/// Each area counts the same, however many features it is split into: an
/// area's score is the mean weight of its features, and the overall score is
/// the mean of the areas, as a percent rounded half up.
fn score(features: &[Feature]) -> u32 {
    let areas = areas(features);
    let mean: f64 = areas
        .iter()
        .map(|(_, list)| {
            let (got, count) = tally(list);
            f64::from(got) / f64::from(4 * count)
        })
        .sum::<f64>()
        / areas.len() as f64;
    (100.0 * mean + 0.5).floor() as u32
}

/// The README's word for an area with `got` quarters over `count` features:
/// Works from 85% up, Mostly works from 60%, Missing at 0, else Partial.
fn label(got: u32, count: u32) -> &'static str {
    let most = 4 * count;
    if 100 * got >= 85 * most {
        "Works"
    } else if 100 * got >= 60 * most {
        "Mostly works"
    } else if got == 0 {
        "Missing"
    } else {
        "Partial"
    }
}

/// The worst aspect ratio of a row of `sizes` laid along a side of length
/// `side`.
fn worst(sizes: &[f64], side: f64) -> f64 {
    let sum: f64 = sizes.iter().sum();
    sizes
        .iter()
        .map(|&s| {
            let ratio = side * side * s / (sum * sum);
            ratio.max(1.0 / ratio)
        })
        .fold(0.0, f64::max)
}

/// Squarified treemap (Bruls, Huizing and van Wijk, 2000): tiles for `sizes`,
/// in order, filling `rect`, each tile's area proportional to its size.
fn squarify(sizes: &[f64], rect: Rect) -> Vec<Rect> {
    let total: f64 = sizes.iter().sum();
    let scale = rect.w * rect.h / total;
    let mut left: Vec<f64> = sizes.iter().map(|s| s * scale).collect();
    let mut free = rect;
    let mut tiles = Vec::with_capacity(sizes.len());
    while !left.is_empty() {
        let side = free.w.min(free.h);
        let mut take = 1;
        while take < left.len() && worst(&left[..=take], side) <= worst(&left[..take], side) {
            take += 1;
        }
        let row: Vec<f64> = left.drain(..take).collect();
        let sum: f64 = row.iter().sum();
        if free.w >= free.h {
            let width = if left.is_empty() {
                free.w
            } else {
                sum / free.h
            };
            let mut y = free.y;
            for (i, s) in row.iter().enumerate() {
                let h = if i + 1 == row.len() {
                    free.y + free.h - y
                } else {
                    s / width
                };
                tiles.push(Rect {
                    x: free.x,
                    y,
                    w: width,
                    h,
                });
                y += h;
            }
            free = Rect {
                x: free.x + width,
                w: free.w - width,
                ..free
            };
        } else {
            let height = if left.is_empty() {
                free.h
            } else {
                sum / free.w
            };
            let mut x = free.x;
            for (i, s) in row.iter().enumerate() {
                let w = if i + 1 == row.len() {
                    free.x + free.w - x
                } else {
                    s / height
                };
                tiles.push(Rect {
                    x,
                    y: free.y,
                    w,
                    h: height,
                });
                x += w;
            }
            free = Rect {
                y: free.y + height,
                h: free.h - height,
                ..free
            };
        }
    }
    tiles
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The treemap: one block per area, all the same size, and inside each block
/// one tile per feature, coloured by its state.
fn map(features: &[Feature], theme: Theme) -> String {
    let areas = areas(features);
    let blocks = squarify(
        &vec![1.0; areas.len()],
        Rect {
            x: 0.0,
            y: LEGEND,
            w: WIDTH,
            h: HEIGHT - LEGEND,
        },
    );
    let mut svg = String::new();
    let _ = writeln!(
        svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{HEIGHT}" viewBox="0 0 {WIDTH} {HEIGHT}" font-family="-apple-system, Segoe UI, Helvetica, Arial, sans-serif" role="img">"#
    );
    let _ = writeln!(
        svg,
        "<title>Progress map: one tile per feature of docs/PROGRESS.md, by state</title>"
    );
    let _ = writeln!(
        svg,
        r#"<rect width="{WIDTH}" height="{HEIGHT}" fill="{}"/>"#,
        theme.background()
    );
    let mut x = 6.0;
    for state in STATES {
        let _ = writeln!(
            svg,
            r#"<rect x="{x:.1}" y="9" width="12" height="12" rx="2" fill="{}"/><text x="{:.1}" y="19.5" font-size="12" fill="{}">{}</text>"#,
            state.colour(theme),
            x + 17.0,
            theme.text(),
            state.word()
        );
        x += 17.0 + 8.0 * state.word().len() as f64 + 18.0;
    }
    for ((area, list), block) in areas.iter().zip(blocks) {
        let (got, count) = tally(list);
        let _ = writeln!(
            svg,
            r#"<text x="{:.1}" y="{:.1}" font-size="11.5" font-weight="600" fill="{}">{}</text><text x="{:.1}" y="{:.1}" font-size="11.5" text-anchor="end" fill="{}">{}%</text>"#,
            block.x + 5.0,
            block.y + 13.0,
            theme.text(),
            escape(area),
            block.x + block.w - 5.0,
            block.y + 13.0,
            theme.text(),
            percent(got, count)
        );
        let inner = Rect {
            x: block.x + 3.0,
            y: block.y + HEADER,
            w: block.w - 6.0,
            h: block.h - HEADER - 3.0,
        };
        for (f, tile) in list.iter().zip(squarify(&vec![1.0; list.len()], inner)) {
            square(&mut svg, tile, f, theme);
        }
    }
    svg.push_str("</svg>\n");
    svg
}

/// One feature's tile, with its name and state as a tooltip.
fn square(svg: &mut String, tile: Rect, f: &Feature, theme: Theme) {
    let _ = writeln!(
        svg,
        r#"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="2" fill="{}" stroke="{}" stroke-width="2"><title>{}: {}</title></rect>"#,
        tile.x,
        tile.y,
        tile.w,
        tile.h,
        f.state.colour(theme),
        theme.background(),
        escape(&f.name),
        f.state.word()
    );
}

fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let after = text.split_once(start)?.1;
    Some(after.split_once(end)?.0.trim())
}

/// A two-part badge, "progress score" and the percent, drawn here so the
/// README needs no image from outside the repository.
fn badge(score: u32) -> String {
    let colour = match score {
        85.. => "#1f8a3b",
        60..=84 => "#7a9a1f",
        _ => "#e3892b",
    };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="146" height="20" role="img">
<title>Progress score: {score}%</title>
<rect width="102" height="20" rx="3" fill="#555"/>
<rect x="98" width="48" height="20" rx="3" fill="{colour}"/>
<rect x="98" width="4" height="20" fill="{colour}"/>
<g fill="#fff" font-family="Verdana, DejaVu Sans, sans-serif" font-size="11">
<text x="8" y="14">progress score</text>
<text x="109" y="14">{score}%</text>
</g>
</svg>
"##
    )
}

/// Compares a generated file with the one in the repository, or writes it
/// when `VOCO_UPDATE_PROGRESS` is set.
fn check_file(path: &str, want: &str) {
    if std::env::var_os(UPDATE).is_some() {
        let full = repo_path(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(&full, want).unwrap();
        return;
    }
    assert!(
        repo_file(path) == want,
        "{path} is out of date: run `{UPDATE}=1 cargo test -p voco-core --test progress_map`"
    );
}

fn table() -> Vec<Feature> {
    features(&repo_file("docs/PROGRESS.md")).unwrap()
}

#[test]
fn dark_treemap_matches_the_progress_table() {
    check_file(MAP_DARK, &map(&table(), Theme::Dark));
}

#[test]
fn light_treemap_matches_the_progress_table() {
    check_file(MAP_LIGHT, &map(&table(), Theme::Light));
}

#[test]
fn badge_matches_the_progress_table() {
    check_file(BADGE, &badge(score(&table())));
}

#[test]
fn readme_map_matches_the_progress_table() {
    let readme = repo_file("README.md");
    assert!(
        readme.contains(&format!(r#"<img src="{BADGE}""#)),
        "README.md does not show {BADGE}"
    );
    let picture = between(&readme, "<picture>", "</picture>").expect("README.md has no <picture>");
    for path in [MAP_LIGHT, MAP_DARK] {
        assert!(
            picture.contains(&format!("\"{path}\"")),
            "README.md's <picture> does not show {path}"
        );
    }
}

#[test]
fn map_groups_features_by_area_in_table_order() {
    let rows = [
        one("STEP", State::Verified),
        one("B-rep", State::Missing),
        one("STEP", State::Partial),
    ];
    let grouped: Vec<(&str, Vec<State>)> = areas(&rows)
        .into_iter()
        .map(|(a, list)| (a, list.iter().map(|f| f.state).collect()))
        .collect();
    assert_eq!(
        grouped,
        [
            ("STEP", vec![State::Verified, State::Partial]),
            ("B-rep", vec![State::Missing]),
        ]
    );
}

#[test]
fn readme_status_table_matches_each_areas_score() {
    let rows = table();
    let readme = repo_file("README.md");
    for (area, list) in areas(&rows) {
        let (got, count) = tally(&list);
        let start = format!("| {area} | ");
        let line = readme
            .lines()
            .find(|l| l.starts_with(&start))
            .unwrap_or_else(|| panic!("README.md's status table has no row for {area}"));
        let found = line[start.len()..].split('|').next().unwrap_or("").trim();
        assert_eq!(found, label(got, count), "README.md's state for {area}");
    }
}

#[test]
fn stated_score_matches_the_progress_table() {
    let progress = repo_file("docs/PROGRESS.md");
    let rows = features(&progress).unwrap();
    let want = format!("{SCORE_PREFIX}{}%", score(&rows));
    let found = progress
        .lines()
        .find(|l| l.starts_with(SCORE_PREFIX))
        .expect("docs/PROGRESS.md has no score line");
    assert_eq!(found.trim_end_matches('.'), want);
}

fn one(area: &str, state: State) -> Feature {
    Feature {
        area: area.into(),
        name: "f".into(),
        state,
    }
}

#[test]
fn score_weights_each_state() {
    let only = |state| score(&[one("a", state)]);
    assert_eq!(only(State::Verified), 100);
    assert_eq!(only(State::PeerChecked), 75);
    assert_eq!(only(State::Unchecked), 50);
    assert_eq!(only(State::Partial), 25);
    assert_eq!(only(State::Broken), 0);
    assert_eq!(only(State::Missing), 0);
    assert_eq!(
        score(&[one("a", State::Partial), one("a", State::Missing)]),
        13
    );
    let three = [
        one("a", State::Partial),
        one("a", State::Missing),
        one("a", State::Missing),
    ];
    assert_eq!(score(&three), 8);
}

#[test]
fn peer_checked_sits_between_verified_and_unchecked() {
    assert_eq!(State::parse("peer-checked"), Some(State::PeerChecked));
    assert_eq!(STATES[1], State::PeerChecked);
    let weights: Vec<u32> = STATES.iter().map(|s| s.weight_in_quarters()).collect();
    assert_eq!(weights, [4, 3, 2, 1, 0, 0]);
    for theme in [Theme::Dark, Theme::Light] {
        let colours: Vec<&str> = STATES.iter().map(|s| s.colour(theme)).collect();
        for (i, a) in colours.iter().enumerate() {
            assert!(!colours[i + 1..].contains(a), "{a} is used twice");
        }
    }
    assert_eq!(
        score(&[one("a", State::PeerChecked), one("b", State::Verified)]),
        88
    );
}

#[test]
fn score_counts_each_area_the_same() {
    let rows = [
        one("small", State::Missing),
        one("split", State::Verified),
        one("split", State::Verified),
        one("split", State::Verified),
    ];
    assert_eq!(score(&rows), 50);
}

#[test]
fn area_percent_rounds_half_up() {
    assert_eq!(percent(1, 2), 13);
    assert_eq!(percent(1, 3), 8);
    assert_eq!(percent(4, 1), 100);
    assert_eq!(percent(0, 5), 0);
}

#[test]
fn labels_change_exactly_at_85_and_60_percent() {
    assert_eq!(label(17, 5), "Works");
    assert_eq!(label(67, 20), "Mostly works");
    assert_eq!(label(12, 5), "Mostly works");
    assert_eq!(label(47, 20), "Partial");
    assert_eq!(label(1, 100), "Partial");
    assert_eq!(label(0, 3), "Missing");
    assert_eq!(label(4, 1), "Works");
}

#[test]
fn table_with_an_unknown_state_is_refused() {
    let text =
        "## Features\n\n| A | F | P | S | E |\n|---|---|---|---|---|\n| a | f | p | works | e |\n";
    let err = features(text)
        .err()
        .expect("an unknown state must be refused");
    assert!(err.contains("works"), "{err}");
}

#[test]
fn squarify_lays_out_the_papers_example() {
    // Sizes 6, 6, 4, 3, 2, 2, 1 in a 6 by 4 rectangle, worked by hand: the
    // two 6s make a column 3 wide on the left (a third 6 would make a 4 to 1
    // tile), then the 4 and the 3 a row 7/3 high across the top of what is
    // left.
    let tiles = squarify(
        &[6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0],
        Rect {
            x: 0.0,
            y: 0.0,
            w: 6.0,
            h: 4.0,
        },
    );
    let want = [
        Rect {
            x: 0.0,
            y: 0.0,
            w: 3.0,
            h: 2.0,
        },
        Rect {
            x: 0.0,
            y: 2.0,
            w: 3.0,
            h: 2.0,
        },
        Rect {
            x: 3.0,
            y: 0.0,
            w: 12.0 / 7.0,
            h: 7.0 / 3.0,
        },
        Rect {
            x: 3.0 + 12.0 / 7.0,
            y: 0.0,
            w: 9.0 / 7.0,
            h: 7.0 / 3.0,
        },
    ];
    for (got, want) in tiles.iter().zip(want) {
        let close = (got.x - want.x).abs() < 1e-12
            && (got.y - want.y).abs() < 1e-12
            && (got.w - want.w).abs() < 1e-12
            && (got.h - want.h).abs() < 1e-12;
        assert!(close, "{got:?} is not {want:?}");
    }
    assert_eq!(tiles.len(), 7);
}

#[test]
fn squarify_fills_its_rectangle_without_overlap() {
    let outer = Rect {
        x: 10.0,
        y: 20.0,
        w: 300.0,
        h: 170.0,
    };
    for n in 1..=12 {
        let sizes: Vec<f64> = (1..=n).map(|i| f64::from(i % 4 + 1)).collect();
        let tiles = squarify(&sizes, outer);
        assert_eq!(tiles.len(), sizes.len());
        let total: f64 = sizes.iter().sum();
        for (t, s) in tiles.iter().zip(&sizes) {
            let want = s / total * outer.w * outer.h;
            assert!((t.w * t.h - want).abs() < 1e-9 * want, "n = {n}");
            assert!(t.x >= outer.x - 1e-9 && t.y >= outer.y - 1e-9, "n = {n}");
            assert!(t.x + t.w <= outer.x + outer.w + 1e-9, "n = {n}");
            assert!(t.y + t.h <= outer.y + outer.h + 1e-9, "n = {n}");
        }
        for (i, a) in tiles.iter().enumerate() {
            for b in &tiles[i + 1..] {
                let apart = a.x + a.w <= b.x + 1e-9
                    || b.x + b.w <= a.x + 1e-9
                    || a.y + a.h <= b.y + 1e-9
                    || b.y + b.h <= a.y + 1e-9;
                assert!(apart, "n = {n}: {a:?} overlaps {b:?}");
            }
        }
    }
}
