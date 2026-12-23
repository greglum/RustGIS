//! Times a sort by the public `cmp_values`, the order of the attribute table's text columns.
//! For the `rustgis-data` crate: copy to `crates/data/examples/`, then
//! `cargo run --release -p rustgis-data --example text_compare_fold` on both commits.
//! Rows of the same kind and size must show the same order digest on both.

use std::hint::black_box;
use std::time::Instant;

use rustgis_data::ValueRef;
use rustgis_data::value::cmp_values;

const REPS: usize = 5;

struct Lcg(u64);

impl Lcg {
    fn next(&mut self, below: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize % below
    }
}

/// Row numbers `0..n`, shuffled, so that keys made from them are distinct and in no order.
fn shuffled(n: usize, rng: &mut Lcg) -> Vec<usize> {
    let mut ids: Vec<usize> = (0..n).collect();
    for i in (1..n).rev() {
        ids.swap(i, rng.next(i + 1));
    }
    ids
}

/// A distinct name of mixed case for `id`: seven letters, a fifth of the names all in capitals.
fn name(id: usize, letters: &[char], capitals: &[char]) -> String {
    // An odd multiplier spreads neighbouring ids over the alphabet and keeps them distinct.
    let mut v = (id as u64).wrapping_mul(2_654_435_761) & 0xFFFF_FFFF;
    let mut out = String::new();
    for i in 0..7 {
        let from = if i == 0 || id.is_multiple_of(5) { capitals } else { letters };
        out.push(from[(v % from.len() as u64) as usize]);
        v /= from.len() as u64;
    }
    out
}

fn keys(kind: &str, n: usize) -> Vec<String> {
    let mut rng = Lcg(1);
    let ids = shuffled(n, &mut rng);
    let ascii: Vec<char> = ('a'..='z').collect();
    let ascii_capitals: Vec<char> = ('A'..='Z').collect();
    // Greek alpha to omega without the final sigma, so every letter has a capital.
    let greek: Vec<char> = ('α'..='ω').filter(|c| *c != 'ς').collect();
    let greek_capitals: Vec<char> = ('Α'..='Ω').filter(|c| c.is_alphabetic()).collect();
    ids.into_iter()
        .map(|id| match kind {
            "short ASCII names" => name(id, &ascii, &ascii_capitals),
            "long ASCII, shared start" => format!("Springfield Township, North Washington Street, Building {id:07}"),
            "few distinct ASCII names" => name(id % 50, &ascii, &ascii_capitals),
            _ => name(id, &greek, &greek_capitals),
        })
        .collect()
}

fn median(mut ms: Vec<f64>) -> f64 {
    ms.sort_by(f64::total_cmp);
    ms[ms.len() / 2]
}

fn main() {
    println!("| keys | rows | median ms | min ms | max ms | order digest |");
    println!("|---|---|---|---|---|---|");
    for kind in ["short ASCII names", "long ASCII, shared start", "few distinct ASCII names", "Greek names (control)"] {
        for n in [100_000, 200_000, 400_000, 1_000_000] {
            let keys = keys(kind, n);
            let mut times = Vec::new();
            let mut digest = 0_u64;
            for _ in 0..REPS {
                // Row numbers are sorted, as the table does, afresh each time.
                let mut rows: Vec<usize> = (0..n).collect();
                let start = Instant::now();
                rows.sort_by(|a, b| cmp_values(ValueRef::Text(&keys[*a]), ValueRef::Text(&keys[*b])));
                times.push(start.elapsed().as_secs_f64() * 1000.0);
                digest = black_box(&rows).iter().fold(0, |h: u64, r| (h ^ *r as u64).wrapping_mul(0x0100_0000_01B3).rotate_left(5));
            }
            let (min, max) = times.iter().fold((f64::MAX, 0.0_f64), |(lo, hi), t| (lo.min(*t), hi.max(*t)));
            println!("| {kind} | {n} | {:.1} | {min:.1} | {max:.1} | {digest:016x} |", median(times));
        }
    }
}
