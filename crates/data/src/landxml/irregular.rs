//! An `IrregularLine` (a river bank, say): the points of its list, and what is left out of them.

use std::borrow::Cow;

use roxmltree::Node;
use rustgis_geom::Coord;

use super::local;
use crate::loss::{LossCode, Note};
use crate::{DataError, Result};

/// What is left out of a shape's CoordGeom, or of a layer's shapes together.
#[derive(Default)]
pub(super) struct Lost {
    /// Point references (a Start or End) that can't be read.
    pub(super) references: usize,
    /// Points of an IrregularLine's list that can't be read.
    pub(super) listed: usize,
    /// Shapes with elevations in an IrregularLine's list.
    pub(super) heights: usize,
}

impl Lost {
    /// Adds what one more shape lost.
    pub(super) fn add(&mut self, shape: &Lost) {
        self.references += shape.references;
        self.listed += shape.listed;
        self.heights += shape.heights;
    }

    /// What `layer` says of the lists of its shapes.
    pub(super) fn notes(&self, layer: &str) -> Vec<Note> {
        let mut notes = Vec::new();
        if self.listed > 0 {
            let what = if self.listed == 1 {
                "IrregularLine point couldn't be read and was left out of its shape"
            } else {
                "IrregularLine points couldn't be read and were left out of their shapes"
            };
            notes.push(Note::loss(LossCode::DroppedGeometry, format!("{layer}: {} LandXML {what}", self.listed)));
        }
        if self.heights > 0 {
            notes.push(Note::loss(LossCode::DroppedZm, format!("{layer}: {}", crate::zm_note(Some(self.heights as u64)))));
        }
        notes
    }
}

/// The list of an IrregularLine: its text, and how many numbers of it make a point. One element can
/// hold as many points as the file has room for, so the text stays in the document.
pub(super) struct Listed<'a> {
    text: Cow<'a, str>,
    size: usize,
    count: usize,
}

impl<'a> Listed<'a> {
    /// Finds the list of `line` and counts its numbers, looking at Cancel.
    pub(super) fn of(line: &Node<'a, '_>) -> Result<Option<Listed<'a>>> {
        let list = line.children().filter(|c| c.is_element()).find_map(|c| match local(&c) {
            "PntList2D" => Some((c, 2)),
            "PntList3D" => Some((c, 3)),
            _ => None,
        });
        let Some((list, size)) = list else { return Ok(None) };
        let pieces = || list.children().filter(|t| t.is_text()).filter_map(|t| t.text());
        let mut texts = pieces();
        let text = match (texts.next(), texts.next()) {
            (None, _) => Cow::Borrowed(""),
            (Some(whole), None) => Cow::Borrowed(whole),
            // A comment splits the text, maybe inside a number, so its pieces are joined.
            _ => {
                let mut joined = String::new();
                joined.try_reserve_exact(pieces().map(str::len).sum::<usize>()).map_err(|_| no_memory())?;
                for piece in pieces() {
                    crate::progress::check()?;
                    joined.push_str(piece);
                }
                Cow::Owned(joined)
            }
        };
        let mut count = 0;
        for (k, _) in text.split_whitespace().enumerate() {
            if k.is_multiple_of(1 << 16) {
                crate::progress::check()?;
            }
            count = k + 1;
        }
        Ok(Some(Listed { text, size, count }))
    }

    /// The most points the list adds to a path: none when its numbers don't make whole points.
    pub(super) fn points(&self) -> usize {
        if self.count.is_multiple_of(self.size) { self.count / self.size } else { 0 }
    }
}

pub(super) fn no_memory() -> DataError {
    DataError::Format("not enough memory for the points of a LandXML shape".into())
}

/// Adds a point to a path, unless it is the path's last one.
pub(super) fn push_apart(path: &mut Vec<Coord>, c: Coord) {
    if path.last() != Some(&c) {
        path.push(c);
    }
}

/// Adds the points of an IrregularLine's list to a path its Start was just added to:
/// `northing easting` pairs (`PntList2D`), or triples with an elevation (`PntList3D`), which is
/// dropped; one that isn't a finite number (`NaN`, `INF`) counts as none, as `nez` reads a
/// Start's or End's. The schema says the list should repeat the Start and End; one with only the
/// points between them reads the same, and which way it runs is judged by its first and last points
/// that can be read. A list whose numbers don't make whole points is left out whole: one missing
/// from it would put every point after it in the wrong place. The caller makes the path's room.
pub(super) fn push_listed(list: &Listed, start: Option<Coord>, end: Option<Coord>, path: &mut Vec<Coord>, lost: &mut Lost) -> Result<()> {
    if !list.count.is_multiple_of(list.size) {
        lost.listed += list.count.div_ceil(list.size);
        return Ok(());
    }
    let from = path.len();
    let (mut first, mut heights) = (None, false);
    let mut numbers = list.text.split_whitespace().map(|t| t.parse::<f64>().ok());
    for k in 0..list.points() {
        if k.is_multiple_of(1 << 16) {
            crate::progress::check()?;
        }
        let (n, e) = (numbers.next().flatten(), numbers.next().flatten());
        // A pair has no elevation, which reads as one that is `NaN`.
        let z = if list.size == 3 { numbers.next().flatten() } else { Some(f64::NAN) };
        match (n, e, z) {
            (Some(n), Some(e), Some(z)) if n.is_finite() && e.is_finite() => {
                heights |= z.is_finite();
                let c = Coord::new(e, n);
                first.get_or_insert(c);
                push_apart(path, c);
            }
            _ => lost.listed += 1,
        }
    }
    if heights {
        lost.heights = 1;
    }
    // A list from the End to the Start is the same line written backwards. Its last point is the
    // Start, which the path has already.
    if first.is_some() && first == end && start != end && path.last() == start.as_ref() {
        path.pop();
        if let Some(listed) = path.get_mut(from..) {
            listed.reverse();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use rustgis_geom::Coord;

    use crate::landxml::read;
    use crate::loss::LossCode;
    use crate::{Dataset, Geometry, ReadReport};

    type Said = Vec<(String, Option<LossCode>)>;

    /// A file of one parcel and one alignment, each a Line and then `river`, read.
    fn river_layers(river: &str) -> Vec<(Dataset, ReadReport)> {
        let geom = format!("<CoordGeom><Line><Start>0 0</Start><End>0 100</End></Line>{river}</CoordGeom>");
        let xml = format!(
            r#"<LandXML><CoordinateSystem epsgCode="2193"/><Parcels><Parcel name="Lot">{geom}</Parcel></Parcels><Alignments><Alignment name="Bank">{geom}</Alignment></Alignments></LandXML>"#
        );
        read("r.xml", xml.as_bytes(), None).unwrap()
    }

    /// The two shapes of [`river_layers`] and what the layers say of them.
    fn river_bank(river: &str) -> (Vec<Coord>, Vec<Coord>, Said) {
        let layers = river_layers(river);
        let Some(Geometry::Polygon(lot)) = &layers[0].0.features[0].geometry else { panic!("{:?}", layers[0].0) };
        let Some(Geometry::Line(bank)) = &layers[1].0.features[0].geometry else { panic!("{:?}", layers[1].0) };
        let said = layers.iter().flat_map(|(_, r)| r.messages.iter().map(|m| (m.as_str().to_string(), m.loss)));
        // Where a place falls outside the system's area isn't asked here.
        let said = said.filter(|(m, _)| m.contains("LandXML") || m.contains("Z or M")).collect();
        (lot[0][0].clone(), bank[0].clone(), said)
    }

    /// An IrregularLine (a river bank) is read through the points of its list, whether or not the
    /// list repeats the Start and End, as the same bank drawn in Lines is.
    #[test]
    fn an_irregular_line_keeps_the_points_of_its_list() {
        let at = |n: f64, e: f64| Coord::new(e, n);
        let bank = vec![at(0.0, 0.0), at(0.0, 100.0), at(40.0, 110.0), at(90.0, 60.0), at(80.0, 0.0)];
        let lot: Vec<Coord> = bank.iter().copied().chain([at(0.0, 0.0)]).collect();
        let lines = "<Line><Start>0 100</Start><End>40 110</End></Line><Line><Start>40 110</Start><End>90 60</End></Line><Line><Start>90 60</Start><End>80 0</End></Line>";
        assert_eq!(river_bank(lines), (lot.clone(), bank.clone(), Vec::new()));
        for list in [
            "0 100 40 110 90 60 80 0",
            "40 110 90 60",
            "0 100 40 110 90 60",
            "\n 40.0 110.0\n 90.0 60.0 80.0 0.0\n",
            "80 0 90 60 40 110 0 100",
        ] {
            let river = format!("<IrregularLine><Start>0 100</Start><End>80 0</End><PntList2D>{list}</PntList2D></IrregularLine>");
            assert_eq!(river_bank(&river), (lot.clone(), bank.clone(), Vec::new()), "{list}");
        }
        // A list that ends elsewhere loses nothing: the line runs from the Start, through it, to the End.
        let river = "<IrregularLine><Start>0 100</Start><End>80 0</End><PntList2D>1 101 40 110 81 1</PntList2D></IrregularLine>";
        let (_, line, said) = river_bank(river);
        assert_eq!(line, [at(0.0, 0.0), at(0.0, 100.0), at(1.0, 101.0), at(40.0, 110.0), at(81.0, 1.0), at(80.0, 0.0)]);
        assert_eq!(said, []);
        // Nor does one that goes back through the End, or a line without an End.
        for (ends, list, rest) in [
            (
                "<Start>0 100</Start><End>80 0</End>",
                "0 100 80 0 40 110 0 100",
                vec![at(80.0, 0.0), at(40.0, 110.0), at(0.0, 100.0), at(80.0, 0.0)],
            ),
            ("<Start>0 100</Start>", "0 100 40 110 0 100", vec![at(40.0, 110.0), at(0.0, 100.0)]),
        ] {
            let (_, line, said) = river_bank(&format!("<IrregularLine>{ends}<PntList2D>{list}</PntList2D></IrregularLine>"));
            assert_eq!(line, [vec![at(0.0, 0.0), at(0.0, 100.0)], rest].concat(), "{list}");
            assert_eq!(said, []);
        }
        // Elevations are dropped, as RustGIS keeps x and y, and said with each layer.
        let river =
            "<IrregularLine><Start>0 100</Start><End>80 0</End><PntList3D>0 100 5 40 110 6 90 60 7 80 0 8</PntList3D></IrregularLine>";
        let heights = |layer: &str| (format!("{layer}: {}", crate::zm_note(Some(1))), Some(LossCode::DroppedZm));
        assert_eq!(river_bank(river), (lot.clone(), bank.clone(), vec![heights("r parcels"), heights("r alignments")]));
        // An infinite elevation is none, as `NaN` is.
        let river = "<IrregularLine><Start>0 100</Start><End>80 0</End><PntList3D>40 110 INF 90 60 -INF</PntList3D></IrregularLine>";
        assert_eq!(river_bank(river), (lot.clone(), bank.clone(), Vec::new()));
        // `NaN` is no elevation, as in every other point of the file.
        let river = "<IrregularLine><Start>0 100</Start><End>80 0</End><PntList3D>40 110 NaN 90 60 NaN</PntList3D></IrregularLine>";
        assert_eq!(river_bank(river), (lot, bank, Vec::new()));
    }

    /// A point of the list that can't be read is left out alone; numbers that don't make whole
    /// points leave out the list, as any of them could be the one missing. Both are said, with each
    /// layer, so a layer read alone says its own.
    #[test]
    fn irregular_line_points_that_cant_be_read_are_said() {
        let at = |n: f64, e: f64| Coord::new(e, n);
        let river = |list: &str| {
            format!(
                "<Line><Start>0 100</Start><End>50 100</End></Line><IrregularLine><Start>50 100</Start><End>80 0</End>{list}</IrregularLine>"
            )
        };
        let said =
            |what: &str| ["r parcels", "r alignments"].map(|layer| (format!("{layer}: {what}"), Some(LossCode::DroppedGeometry))).to_vec();
        let one = said("1 LandXML IrregularLine point couldn't be read and was left out of its shape");
        let two = said("2 LandXML IrregularLine points couldn't be read and were left out of their shapes");
        let straight = [at(0.0, 0.0), at(0.0, 100.0), at(50.0, 100.0), at(80.0, 0.0)];
        for list in
            ["<PntList2D>x 110 90 60</PntList2D>", "<PntList2D>NaN 110 90 60</PntList2D>", "<PntList3D>40 110 x 90 60 NaN</PntList3D>"]
        {
            let (_, line, notes) = river_bank(&river(list));
            assert_eq!((line, notes), (vec![straight[0], straight[1], straight[2], at(90.0, 60.0), straight[3]], one.clone()), "{list}");
        }
        for list in ["<PntList2D>40 110 90</PntList2D>", "<PntList3D>40 110 5 90</PntList3D>"] {
            let (_, line, notes) = river_bank(&river(list));
            assert_eq!((line, notes), (straight.to_vec(), two.clone()), "{list}");
        }
    }

    /// Room is made for every point of a list and every end of a segment, and what points repeated
    /// and ends shared leave unused is given back.
    #[test]
    fn a_shape_keeps_little_spare_room() {
        let list = "40 110 ".repeat(1000);
        let river = format!("<IrregularLine><Start>0 100</Start><End>80 0</End><PntList2D>{list}</PntList2D></IrregularLine>");
        let layers = river_layers(&river);
        // The shapes as they are stored: `features[0]` is a copy, which never has room to spare.
        let Some(Geometry::Polygon(lot)) = layers[0].0.features.geometry(0) else { panic!("{:?}", layers[0].0) };
        let Some(Geometry::Line(bank)) = layers[1].0.features.geometry(0) else { panic!("{:?}", layers[1].0) };
        for (shape, len) in [(&lot[0][0], 5), (&bank[0], 4)] {
            assert_eq!(shape.len(), len);
            // An allocator may round the room up, so the test is of the thousand, not of one.
            assert!(shape.capacity() < 100, "room for {} points, {len} kept", shape.capacity());
        }
        // Lines end to end share their ends: 100 of them are 102 points with the Line before them.
        let lines: String = (0..100).map(|k| format!("<Line><Start>{k} 100</Start><End>{} 100</End></Line>", k + 1)).collect();
        let layers = river_layers(&lines);
        let Some(Geometry::Polygon(lot)) = layers[0].0.features.geometry(0) else { panic!("{:?}", layers[0].0) };
        let Some(Geometry::Line(bank)) = layers[1].0.features.geometry(0) else { panic!("{:?}", layers[1].0) };
        for (shape, len) in [(&lot[0][0], 103), (&bank[0], 102)] {
            assert_eq!(shape.len(), len);
            assert!(shape.capacity() < 120, "room for {} points, {len} kept", shape.capacity());
        }
    }

    #[test]
    fn irregular_lines_and_a_line_in_one_shape_keep_their_points_in_order() {
        let at = |n: f64, e: f64| Coord::new(e, n);
        let river = [
            "<IrregularLine><Start>0 100</Start><End>80 0</End><PntList2D>40 110 90 60</PntList2D></IrregularLine>",
            "<IrregularLine><Start>80 0</Start><End>60 -40</End><PntList2D>75 -10 70 -30</PntList2D></IrregularLine>",
            "<Line><Start>60 -40</Start><End>20 -50</End></Line>",
        ];
        let bank = vec![
            at(0.0, 0.0),
            at(0.0, 100.0),
            at(40.0, 110.0),
            at(90.0, 60.0),
            at(80.0, 0.0),
            at(75.0, -10.0),
            at(70.0, -30.0),
            at(60.0, -40.0),
            at(20.0, -50.0),
        ];
        let lot = [bank.clone(), vec![at(0.0, 0.0)]].concat();
        assert_eq!(river_bank(&river.concat()), (lot, bank, Vec::new()));
    }

    #[test]
    fn an_empty_list_is_a_straight_line() {
        let at = |n: f64, e: f64| Coord::new(e, n);
        let (_, line, said) = river_bank("<IrregularLine><Start>0 100</Start><End>80 0</End><PntList2D/></IrregularLine>");
        assert_eq!(line, [at(0.0, 0.0), at(0.0, 100.0), at(80.0, 0.0)]);
        assert_eq!(said, []);
    }

    #[test]
    fn listed_numbers_with_an_exponent_are_read() {
        let at = |n: f64, e: f64| Coord::new(e, n);
        let river = "<IrregularLine><Start>0 100</Start><End>80 0</End><PntList2D>1e2 5E1</PntList2D></IrregularLine>";
        let (_, line, said) = river_bank(river);
        assert_eq!(line, [at(0.0, 0.0), at(0.0, 100.0), at(100.0, 50.0), at(80.0, 0.0)]);
        assert_eq!(said, []);
    }
}
