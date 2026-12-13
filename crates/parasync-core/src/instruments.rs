//! Catalogue of the instrument classes found in `.rlrr` charts.
//!
//! Charts reference instruments by class name (for example `BP_Snare_C`) and
//! events by instance name (`BP_Snare_C_1`). Every class gets a visual style;
//! classes that are not in the catalogue are still playable and get a style
//! derived from the closest known family.

/// How a note of an instrument is drawn on the highway.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shape {
    /// Round gem (hi-hats, crashes, rides...).
    Cymbal,
    /// Rounded rectangle (snare, toms...).
    Drum,
    /// Full width bar under every lane.
    Kick,
    /// Diamond (hand percussion and pitched percussion).
    Percussion,
}

/// Static description of an instrument class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Instrument {
    /// Class name as used in `.rlrr` files.
    pub class: &'static str,
    /// Human readable name.
    pub name: &'static str,
    /// Two/three letter label drawn on the hit receptors.
    pub short: &'static str,
    /// RGB color.
    pub color: u32,
    pub shape: Shape,
}

const fn inst(class: &'static str, name: &'static str, short: &'static str, color: u32, shape: Shape) -> Instrument {
    Instrument { class, name, short, color, shape }
}

/// Kick drum class. Kick notes are drawn as a bar across the highway.
pub const KICK: &str = "BP_Kick_C";

/// Every known class, in the default left-to-right lane order.
pub const CATALOGUE: &[Instrument] = &[
    inst("BP_HiHat_C", "Hi-Hat", "HH", 0x22d3ee, Shape::Cymbal),
    inst("BP_Crash15_C", "Crash 15\"", "CR", 0xa855f7, Shape::Cymbal),
    inst("BP_Crash13_C", "Crash 13\"", "C13", 0xd946ef, Shape::Cymbal),
    inst("BP_Splash_C", "Splash", "SP", 0xf472b6, Shape::Cymbal),
    inst("BP_Snare_C", "Snare", "SN", 0xef4444, Shape::Drum),
    inst("BP_Tom1_C", "Tom 1", "T1", 0x3b82f6, Shape::Drum),
    inst("BP_Tom2_C", "Tom 2", "T2", 0x22c55e, Shape::Drum),
    inst("BP_Tom3_C", "Tom 3", "T3", 0x14b8a6, Shape::Drum),
    inst("BP_FloorTom_C", "Floor Tom", "FT", 0x8b5cf6, Shape::Drum),
    inst("BP_FloorTom2_C", "Floor Tom 2", "FT2", 0x6366f1, Shape::Drum),
    inst("BP_Crash17_C", "Crash 17\"", "CR2", 0xfb923c, Shape::Cymbal),
    inst("BP_Ride17_C", "Ride 17\"", "RD", 0xfacc15, Shape::Cymbal),
    inst("BP_Ride20_C", "Ride 20\"", "RD2", 0xf59e0b, Shape::Cymbal),
    inst("BP_China15_C", "China", "CH", 0xa3e635, Shape::Cymbal),
    inst("BP_Cowbell_C", "Cowbell", "CB", 0xfde68a, Shape::Percussion),
    inst("BP_Tambourine1_C", "Tambourine", "TB", 0xfca5a5, Shape::Percussion),
    inst("BP_Tambourine2_C", "Tambourine 2", "TB2", 0xfda4af, Shape::Percussion),
    inst("BP_Triangle_C", "Triangle", "TR", 0xe2e8f0, Shape::Percussion),
    inst("BP_BongoH_C", "Bongo High", "BH", 0xfdba74, Shape::Drum),
    inst("BP_BongoL_C", "Bongo Low", "BL", 0xea580c, Shape::Drum),
    inst("BP_Timpani1_C", "Timpani 1", "TI1", 0xc084fc, Shape::Drum),
    inst("BP_Timpani2_C", "Timpani 2", "TI2", 0x9333ea, Shape::Drum),
    inst("BP_Timpani3_C", "Timpani 3", "TI3", 0x7e22ce, Shape::Drum),
    inst("BP_Gong_C", "Gong", "GO", 0xeab308, Shape::Cymbal),
    inst("BP_Glockenspiel_C", "Glockenspiel", "GL", 0x67e8f9, Shape::Percussion),
    inst("BP_Xylophone_C", "Xylophone", "XY", 0x5eead4, Shape::Percussion),
    inst("BP_Marimba_C", "Marimba", "MA", 0xd97706, Shape::Percussion),
    inst(KICK, "Kick", "BD", 0xff7a18, Shape::Kick),
];

/// Families used to style classes that are not in [`CATALOGUE`].
const FAMILIES: &[(&str, &str)] = &[
    ("BP_HiHat", "BP_HiHat_C"),
    ("BP_China", "BP_China15_C"),
    ("BP_Splash", "BP_Splash_C"),
    ("BP_Crash", "BP_Crash15_C"),
    ("BP_Ride", "BP_Ride17_C"),
    ("BP_Snare", "BP_Snare_C"),
    ("BP_FloorTom", "BP_FloorTom_C"),
    ("BP_Tom", "BP_Tom1_C"),
    ("BP_Kick", KICK),
    ("BP_Tambourine", "BP_Tambourine1_C"),
    ("BP_Timpani", "BP_Timpani1_C"),
    ("BP_Bongo", "BP_BongoH_C"),
    ("BP_Gong", "BP_Gong_C"),
];

const UNKNOWN: Instrument = inst("", "Percussion", "PC", 0x94a3b8, Shape::Percussion);

/// Returns the class of an event instance name: `BP_Tom2_C_2` -> `BP_Tom2_C`.
pub fn class_of(event_name: &str) -> &str {
    match event_name.rsplit_once('_') {
        Some((class, suffix)) if !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()) => class,
        _ => event_name,
    }
}

/// Style for a class. Unknown classes borrow the style of their family.
pub fn lookup(class: &str) -> &'static Instrument {
    if let Some(found) = CATALOGUE.iter().find(|i| i.class == class) {
        return found;
    }
    FAMILIES
        .iter()
        .find(|(prefix, _)| class.starts_with(prefix))
        .and_then(|(_, known)| CATALOGUE.iter().find(|i| i.class == *known))
        .unwrap_or(&UNKNOWN)
}

/// Family of a class: the class without size or number,
/// `BP_Crash17_C` -> `BP_Crash`, `BP_FloorTom2_C` -> `BP_FloorTom`.
pub fn family(class: &str) -> &str {
    class.trim_end_matches("_C").trim_end_matches(|c: char| c.is_ascii_digit())
}

/// Human readable name for any class, including unknown ones.
pub fn display_name(class: &str) -> String {
    if let Some(found) = CATALOGUE.iter().find(|i| i.class == class) {
        return found.name.to_string();
    }
    class.trim_start_matches("BP_").trim_end_matches("_C").replace('_', " ")
}

/// Position of a class in the default lane order.
pub fn default_rank(class: &str) -> usize {
    CATALOGUE.iter().position(|i| i.class == class).unwrap_or(CATALOGUE.len())
}

/// Orders lane classes: first by the user's preferred order, then by the
/// default catalogue order, then alphabetically.
pub fn sort_lanes(classes: &mut [String], preferred: &[String]) {
    let rank = |class: &str| {
        let user = preferred.iter().position(|c| c == class).unwrap_or(usize::MAX);
        (user, default_rank(class))
    };
    classes.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.cmp(b)));
}

/// The user's order completed with every known lane class (kick excluded).
pub fn complete_order(preferred: &[String]) -> Vec<String> {
    let mut all: Vec<String> = CATALOGUE.iter().filter(|i| i.class != KICK).map(|i| i.class.to_string()).collect();
    for class in preferred {
        if !all.contains(class) {
            all.push(class.clone());
        }
    }
    sort_lanes(&mut all, preferred);
    all
}

/// Swaps two lane classes in the user's order and returns the new order.
pub fn swap_lanes(preferred: &[String], a: &str, b: &str) -> Vec<String> {
    let mut order = complete_order(preferred);
    for class in [a, b] {
        if !order.iter().any(|c| c == class) {
            order.push(class.to_string());
        }
    }
    let ia = order.iter().position(|c| c == a).expect("present");
    let ib = order.iter().position(|c| c == b).expect("present");
    order.swap(ia, ib);
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_instance_suffix() {
        assert_eq!(class_of("BP_Tom2_C_2"), "BP_Tom2_C");
        assert_eq!(class_of("BP_HiHat_C_1"), "BP_HiHat_C");
        assert_eq!(class_of("BP_Snare_C"), "BP_Snare_C");
    }

    #[test]
    fn unknown_classes_use_family_style() {
        assert_eq!(lookup("BP_China17_C").class, "BP_China15_C");
        assert_eq!(lookup("BP_Crash19_C").shape, Shape::Cymbal);
        assert_eq!(lookup("BP_Weird_C").name, "Percussion");
        assert_eq!(display_name("BP_Crash19_C"), "Crash19");
    }

    #[test]
    fn user_order_wins() {
        let mut lanes = vec!["BP_Snare_C".to_string(), "BP_HiHat_C".into(), "BP_Ride17_C".into()];
        sort_lanes(&mut lanes, &[]);
        assert_eq!(lanes, ["BP_HiHat_C", "BP_Snare_C", "BP_Ride17_C"]);
        sort_lanes(&mut lanes, &["BP_Ride17_C".into()]);
        assert_eq!(lanes, ["BP_Ride17_C", "BP_HiHat_C", "BP_Snare_C"]);
    }

    #[test]
    fn swapping_keeps_other_lanes() {
        let order = swap_lanes(&[], "BP_Snare_C", "BP_HiHat_C");
        assert_eq!(&order[..2], ["BP_Snare_C", "BP_Crash15_C"]);
        assert_eq!(order.iter().position(|c| c == "BP_HiHat_C"), Some(4));
        let mut lanes = vec!["BP_HiHat_C".to_string(), "BP_Snare_C".into(), "BP_Tom1_C".into()];
        sort_lanes(&mut lanes, &order);
        assert_eq!(lanes, ["BP_Snare_C", "BP_HiHat_C", "BP_Tom1_C"]);
        assert_eq!(complete_order(&order).len(), CATALOGUE.len() - 1);
    }
}
