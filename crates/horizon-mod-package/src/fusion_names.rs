//! Fusion: Horizon's mods and modpacks name Horizon's files (`horizon-extras.txt`,
//! `horizon-mods/...`). On disk Fusion keeps them under its own names (`tools/fusion-names.py`),
//! so what a mod or a pack writes is read with Horizon's name and put under Fusion's.
//! The names are built with `concat!` so that the rename tool leaves them alone.

const NAMES: [(&str, &str); 3] = [
    (concat!("horizon", "-graphics.txt"), "fusion-graphics.txt"),
    (concat!("horizon", "-extras.txt"), "fusion-extras.txt"),
    (concat!("horizon", "-mods"), "fusion-mods"),
];

/// A file or folder of the game folder under Fusion's name.
pub fn name(name: &str) -> &str {
    NAMES
        .iter()
        .find(|(old, _)| *old == name)
        .map_or(name, |(_, new)| new)
}

/// A path inside the game folder whose first part is under Fusion's name.
pub fn path(path: &str) -> String {
    match path.split_once('/') {
        Some((first, rest)) => format!("{}/{rest}", name(first)),
        None => name(path).to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horizon_names_become_fusion_names_and_others_stay() {
        assert_eq!(name(concat!("horizon", "-extras.txt")), "fusion-extras.txt");
        assert_eq!(name("fusion-extras.txt"), "fusion-extras.txt");
        assert_eq!(name("options.txt"), "options.txt");
        assert_eq!(
            path(concat!("horizon", "-mods/.horizon-mod-data/zoom/a.txt")),
            "fusion-mods/.horizon-mod-data/zoom/a.txt"
        );
        assert_eq!(path("resourcepacks/a.zip"), "resourcepacks/a.zip");
    }
}
