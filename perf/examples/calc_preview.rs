//! Times what Calculate Field's dialog runs to preview an expression, on a layer of small square
//! parcels held in UTM zone 31N: before the fix it ran this in every frame.
//! `cargo run --release -p rustgis-engine --example calc_preview -- [--quick]`
use rustgis_engine::cmd::edit::preview_calculation;
use rustgis_engine::data::raster::Crs;
use rustgis_engine::data::{Coord, Dataset, Field, FieldType, Geometry, GeometryType, Value};
use std::hint::black_box;
use std::time::Instant;

const CALLS: usize = 20;

/// `n` squares with 20 m sides, 25 m apart in rows of 1000, with one number field.
fn parcels(n: usize) -> Result<Dataset, String> {
    let utm = Crs::from_epsg(32631).ok_or("EPSG:32631 isn't known")?;
    let mut ds = Dataset::new("parcels", GeometryType::Polygon, vec![Field::new("n", FieldType::Double)]);
    for i in 0..n {
        let (x, y) = (400_000.0 + (i % 1000) as f64 * 25.0, 5_400_000.0 + (i / 1000) as f64 * 25.0);
        let ring = [(x, y), (x, y + 20.0), (x + 20.0, y + 20.0), (x + 20.0, y), (x, y)];
        let ring = ring.map(|(x, y)| Coord::new(x, y)).to_vec();
        ds.push(Some(Geometry::Polygon(vec![vec![ring]])), vec![Value::Float(i as f64)]);
    }
    (ds.held_in, ds.crs) = (utm, Some(utm));
    Ok(ds)
}

/// The median and the slowest of [`CALLS`] calls, in milliseconds.
fn time(expr: &str, ds: &Dataset) -> Result<(f64, f64), String> {
    let mut ms = Vec::with_capacity(CALLS);
    for _ in 0..CALLS {
        let start = Instant::now();
        let preview = preview_calculation(black_box(expr), black_box(ds), 0, &[0, 1, 2], None)?;
        ms.push(start.elapsed().as_secs_f64() * 1000.0);
        if black_box(preview).len() != 3 {
            return Err(format!("{expr}: not three rows"));
        }
    }
    ms.sort_by(f64::total_cmp);
    Ok(((ms[CALLS / 2 - 1] + ms[CALLS / 2]) / 2.0, ms[CALLS - 1]))
}

fn main() -> Result<(), String> {
    let quick = std::env::args().any(|a| a == "--quick");
    let sizes: &[usize] = if quick { &[10_000, 20_000] } else { &[50_000, 100_000, 200_000, 450_000] };
    println!("Calculate Field's preview, one call, {CALLS} calls each (EPSG:32631 parcels)\n");
    println!("| parcels | expression | median ms | slowest ms |");
    println!("|---:|---|---:|---:|");
    for &n in sizes {
        let ds = parcels(n)?;
        for expr in ["$area", "area('ha')", "1 + 1"] {
            let (median, slowest) = time(expr, &ds)?;
            println!("| {n} | `{expr}` | {median:.3} | {slowest:.3} |");
        }
    }
    Ok(())
}
