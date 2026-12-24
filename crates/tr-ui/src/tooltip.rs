//! Vanilla Terraria v1.4.6.2 item hover tooltip model, rarity colors, and modifier formatting.

use tr_core::Color;

const PREFIX_POSITIVE_COLOR: Color = Color::rgb(0x78, 0xBE, 0x78);
const PREFIX_NEGATIVE_COLOR: Color = Color::rgb(0xBE, 0x78, 0x78);
const JOURNEY_COLOR: Color = Color::rgb(0xFF, 0x96, 0xFF);
const FAVORITE_COLOR: Color = Color::rgb(0xFF, 0xC8, 0x00);

const COIN_PLATINUM_COLOR: Color = Color::rgb(0xE5, 0xE4, 0xE2);
const COIN_GOLD_COLOR: Color = Color::rgb(0xFF, 0xD7, 0x00);
const COIN_SILVER_COLOR: Color = Color::rgb(0xC0, 0xC0, 0xC0);
const COIN_COPPER_COLOR: Color = Color::rgb(0xB8, 0x73, 0x33);

/// Return the vanilla Terraria rarity color for an item rarity value.
///
/// Known vanilla rarities are `-13` (Master), `-12` (Expert, static magenta),
/// `-11` (Quest), `-1` (Gray), and `0..=11`. Unknown values fall back to white.
pub fn rarity_color(rarity: i8) -> Color {
    match rarity {
        -13 => Color::rgb(0xFF, 0x28, 0x00),
        -12 => Color::rgb(0xFF, 0x00, 0xFF),
        -11 => Color::rgb(0xFF, 0xAF, 0x00),
        -1 => Color::rgb(0x82, 0x82, 0x82),
        0 => Color::WHITE,
        1 => Color::rgb(0x96, 0x96, 0xFF),
        2 => Color::rgb(0x96, 0xFF, 0x96),
        3 => Color::rgb(0xFF, 0xC8, 0x96),
        4 => Color::rgb(0xFF, 0x96, 0x96),
        5 => Color::rgb(0xFF, 0x96, 0xFF),
        6 => Color::rgb(0xD2, 0xA0, 0xFF),
        7 => Color::rgb(0x96, 0xFF, 0x0A),
        8 => Color::rgb(0xFF, 0xFF, 0x0A),
        9 => Color::rgb(0x05, 0xC8, 0xFF),
        10 => Color::rgb(0xFF, 0x28, 0x64),
        11 => Color::rgb(0xB4, 0x28, 0xFF),
        _ => Color::WHITE,
    }
}

/// Return the rarity color at a given animation tick.
///
/// Master (`-13`) cycles through a fiery orange gradient and Expert (`-12`)
/// cycles through the rainbow. All other rarities are static and return the
/// same value as [`rarity_color`].
pub fn rarity_color_animated(rarity: i8, tick: u64) -> Color {
    match rarity {
        -13 => master_rarity_color(tick),
        -12 => expert_rarity_color(tick),
        other => rarity_color(other),
    }
}

fn master_rarity_color(tick: u64) -> Color {
    let phase = (tick % 120) as u16;
    let triangle = if phase <= 60 { phase } else { 120 - phase };
    let green = 40 + (triangle * 120 / 60) as u8;
    let blue = (triangle * 24 / 60) as u8;
    Color::rgb(255, green, blue)
}

fn expert_rarity_color(tick: u64) -> Color {
    let hue = ((300 + tick % 360) % 360) as u16;
    hue_color(hue)
}

fn hue_color(hue: u16) -> Color {
    let hue = hue % 360;
    let sector = hue / 60;
    let position = hue % 60;
    let rising = (position * 255 / 60) as u8;
    let falling = 255 - rising;
    match sector {
        0 => Color::rgb(255, rising, 0),
        1 => Color::rgb(falling, 255, 0),
        2 => Color::rgb(0, 255, rising),
        3 => Color::rgb(0, falling, 255),
        4 => Color::rgb(rising, 0, 255),
        _ => Color::rgb(255, 0, falling),
    }
}

/// Damage category shown in an item's damage tooltip line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DamageClass {
    /// No damage class suffix.
    #[default]
    None,
    /// Melee damage.
    Melee,
    /// Ranged damage.
    Ranged,
    /// Magic damage.
    Magic,
    /// Summon damage.
    Summon,
    /// Throwing damage.
    Throwing,
}

impl DamageClass {
    fn label(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Melee => Some("melee"),
            Self::Ranged => Some("ranged"),
            Self::Magic => Some("magic"),
            Self::Summon => Some("summon"),
            Self::Throwing => Some("throwing"),
        }
    }
}

/// One prefix modifier line, colored by whether the modifier is beneficial.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrefixModifierLine {
    /// Modifier text, such as `+10% damage`.
    pub text: String,
    /// Whether the modifier is positive (green) or negative (red).
    pub positive: bool,
}

/// All item facts needed to render a vanilla Terraria hover tooltip.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TooltipItemInfo {
    /// Item type identifier.
    pub item_id: u16,
    /// Base item display name.
    pub name: String,
    /// Stack size; values above one are appended to the title.
    pub stack: u16,
    /// Optional item prefix display name.
    pub prefix_name: Option<String>,
    /// Item rarity value (`-13..=11`).
    pub rarity: i8,
    /// Base damage dealt by the item.
    pub damage: i32,
    /// Damage class suffix.
    pub damage_class: DamageClass,
    /// Critical strike chance percentage.
    pub crit_chance: i32,
    /// Use time in ticks.
    pub use_time: u16,
    /// Knockback strength.
    pub knockback: f32,
    /// Pickaxe power percentage.
    pub pick_power: u16,
    /// Axe power percentage.
    pub axe_power: u16,
    /// Hammer power percentage.
    pub hammer_power: u16,
    /// Additional tile placement range.
    pub tile_boost: i8,
    /// Defense granted while equipped.
    pub defense: i32,
    /// Life restored on use.
    pub heal_life: i32,
    /// Mana restored on use.
    pub heal_mana: i32,
    /// Mana consumed on use.
    pub mana_cost: i32,
    /// Buff duration in seconds.
    pub buff_duration_secs: u32,
    /// Whether the item can be equipped.
    pub equipable: bool,
    /// Whether the item is a vanity item.
    pub vanity: bool,
    /// Whether the item is consumable.
    pub consumable: bool,
    /// Whether the item is a crafting material.
    pub material: bool,
    /// Whether the item is ammunition.
    pub ammo: bool,
    /// Whether the item is marked as a favorite.
    pub favorited: bool,
    /// Prefix modifier lines.
    pub prefix_modifiers: Vec<PrefixModifierLine>,
    /// Flavor tooltip lines.
    pub flavor_lines: Vec<String>,
    /// Item value in copper coins.
    pub value_copper: u64,
    /// Whether the item is sold by a shop NPC.
    pub is_shop_item: bool,
    /// Journey research progress as `(researched, required)`.
    pub journey_researched: Option<(u16, u16)>,
}

/// Vanilla Terraria speed label for an item use time in ticks.
pub fn speed_label(use_time: u16) -> &'static str {
    match use_time {
        ..=8 => "Insanely fast speed",
        9..=20 => "Very fast speed",
        21..=25 => "Fast speed",
        26..=30 => "Average speed",
        31..=35 => "Slow speed",
        36..=45 => "Very slow speed",
        46..=55 => "Extremely slow speed",
        _ => "Snail speed",
    }
}

/// Vanilla Terraria knockback label for a knockback strength.
pub fn knockback_label(kb: f32) -> &'static str {
    if kb <= 0.0 {
        "No knockback"
    } else if kb <= 1.5 {
        "Extremely weak knockback"
    } else if kb <= 3.0 {
        "Very weak knockback"
    } else if kb <= 4.0 {
        "Weak knockback"
    } else if kb <= 6.0 {
        "Average knockback"
    } else if kb <= 7.0 {
        "Strong knockback"
    } else if kb <= 9.0 {
        "Very strong knockback"
    } else if kb <= 11.0 {
        "Extremely strong knockback"
    } else {
        "Insane knockback"
    }
}

/// Format copper coins as space-separated coin denominations, omitting zeroes.
///
/// One silver is 100 copper, one gold is 100 silver, and one platinum is 100
/// gold. Zero total copper formats as `0 copper`.
pub fn format_coins(copper: u64) -> String {
    if copper == 0 {
        return "0 copper".to_string();
    }

    let platinum = copper / 1_000_000;
    let gold = (copper / 10_000) % 100;
    let silver = (copper / 100) % 100;
    let copper_coins = copper % 100;

    let mut parts = Vec::with_capacity(4);
    if platinum > 0 {
        parts.push(format!("{platinum} platinum"));
    }
    if gold > 0 {
        parts.push(format!("{gold} gold"));
    }
    if silver > 0 {
        parts.push(format!("{silver} silver"));
    }
    if copper_coins > 0 {
        parts.push(format!("{copper_coins} copper"));
    }
    parts.join(" ")
}

fn coin_color(copper: u64) -> Color {
    if copper >= 1_000_000 {
        COIN_PLATINUM_COLOR
    } else if copper >= 10_000 {
        COIN_GOLD_COLOR
    } else if copper >= 100 {
        COIN_SILVER_COLOR
    } else {
        COIN_COPPER_COLOR
    }
}

/// A single rendered tooltip line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TooltipLine {
    /// Display text.
    pub text: String,
    /// Text color.
    pub color: Color,
    /// Whether this line is the item title.
    pub is_title: bool,
}

impl TooltipLine {
    fn new(text: impl Into<String>, color: Color) -> Self {
        Self {
            text: text.into(),
            color,
            is_title: false,
        }
    }
}

/// A complete item hover tooltip card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TooltipCard {
    /// Lines in top-to-bottom display order.
    pub lines: Vec<TooltipLine>,
    /// Border color, matching the item title's rarity color.
    pub border_color: Color,
}

/// Build the vanilla Terraria item hover tooltip in display order.
pub fn build_item_tooltip(info: &TooltipItemInfo, tick: u64) -> TooltipCard {
    let title_color = rarity_color_animated(info.rarity, tick);
    let mut lines = Vec::new();

    // 1. Title: "[Prefix ]Name[ (stack)]".
    let mut title = String::new();
    if let Some(prefix) = info.prefix_name.as_deref().filter(|p| !p.is_empty()) {
        title.push_str(prefix);
        title.push(' ');
    }
    title.push_str(&info.name);
    if info.stack > 1 {
        title.push_str(&format!(" ({})", info.stack));
    }
    lines.push(TooltipLine {
        text: title,
        color: title_color,
        is_title: true,
    });

    // 2. Favorited tag.
    if info.favorited {
        lines.push(TooltipLine::new("Favorite", FAVORITE_COLOR));
    }

    // 3. Equipable / vanity item.
    if info.vanity {
        lines.push(TooltipLine::new("Vanity item", Color::WHITE));
    } else if info.equipable {
        lines.push(TooltipLine::new("Equipable", Color::WHITE));
    }

    // 4. Weapon stats: damage, crit, speed, and knockback.
    if info.damage > 0 {
        let text = match info.damage_class.label() {
            Some(class) => format!("{} {class} damage", info.damage),
            None => format!("{} damage", info.damage),
        };
        lines.push(TooltipLine::new(text, Color::WHITE));
    }
    if info.crit_chance > 0 {
        lines.push(TooltipLine::new(
            format!("{}% critical strike chance", info.crit_chance),
            Color::WHITE,
        ));
    }
    let is_tool = info.pick_power > 0 || info.axe_power > 0 || info.hammer_power > 0;
    let has_weapon_stats = info.damage > 0 || is_tool;
    if has_weapon_stats && info.use_time > 0 {
        lines.push(TooltipLine::new(speed_label(info.use_time), Color::WHITE));
    }
    if has_weapon_stats {
        lines.push(TooltipLine::new(
            knockback_label(info.knockback),
            Color::WHITE,
        ));
    }

    // 5. Tool stats: pickaxe, axe, hammer, and tile range boost.
    if info.pick_power > 0 {
        lines.push(TooltipLine::new(
            format!("{}% pickaxe power", info.pick_power),
            Color::WHITE,
        ));
    }
    if info.axe_power > 0 {
        lines.push(TooltipLine::new(
            format!("{}% axe power", info.axe_power),
            Color::WHITE,
        ));
    }
    if info.hammer_power > 0 {
        lines.push(TooltipLine::new(
            format!("{}% hammer power", info.hammer_power),
            Color::WHITE,
        ));
    }
    if info.tile_boost > 0 {
        lines.push(TooltipLine::new(
            format!("+{} range", info.tile_boost),
            Color::WHITE,
        ));
    } else if info.tile_boost < 0 {
        lines.push(TooltipLine::new(
            format!("{} range", info.tile_boost),
            Color::WHITE,
        ));
    }

    // 6. Defense, mana cost, restoration, and buff duration.
    if info.defense > 0 {
        lines.push(TooltipLine::new(
            format!("{} defense", info.defense),
            Color::WHITE,
        ));
    }
    if info.mana_cost > 0 {
        lines.push(TooltipLine::new(
            format!("Uses {} mana", info.mana_cost),
            Color::WHITE,
        ));
    }
    if info.heal_life > 0 {
        lines.push(TooltipLine::new(
            format!("Restores {} life", info.heal_life),
            Color::WHITE,
        ));
    }
    if info.heal_mana > 0 {
        lines.push(TooltipLine::new(
            format!("Restores {} mana", info.heal_mana),
            Color::WHITE,
        ));
    }
    if info.buff_duration_secs > 0 {
        let secs = info.buff_duration_secs;
        let text = if secs == 1 {
            "Duration: 1 second".to_string()
        } else {
            format!("Duration: {secs} seconds")
        };
        lines.push(TooltipLine::new(text, Color::WHITE));
    }

    // 7. Consumable, ammo, and material flags.
    if info.consumable {
        lines.push(TooltipLine::new("Consumable", Color::WHITE));
    }
    if info.ammo {
        lines.push(TooltipLine::new("Ammo", Color::WHITE));
    }
    if info.material {
        lines.push(TooltipLine::new("Material", Color::WHITE));
    }

    // 8. Flavor tooltip lines.
    for flavor in &info.flavor_lines {
        lines.push(TooltipLine::new(flavor.clone(), Color::WHITE));
    }

    // 9. Prefix modifier lines.
    for modifier in &info.prefix_modifiers {
        let color = if modifier.positive {
            PREFIX_POSITIVE_COLOR
        } else {
            PREFIX_NEGATIVE_COLOR
        };
        lines.push(TooltipLine::new(modifier.text.clone(), color));
    }

    // 10. Journey research progress.
    if let Some((researched, required)) = info.journey_researched {
        let text = if researched >= required {
            "Researched".to_string()
        } else {
            let remaining = required.saturating_sub(researched);
            format!("Research {remaining} more to unlock")
        };
        lines.push(TooltipLine::new(text, JOURNEY_COLOR));
    }

    // 11. Buy or sell price.
    if info.is_shop_item {
        let price = format_coins(info.value_copper);
        lines.push(TooltipLine::new(
            format!("Buy price: {price}"),
            coin_color(info.value_copper),
        ));
    } else if info.value_copper > 0 {
        let sell_value = info.value_copper / 5;
        let price = format_coins(sell_value);
        lines.push(TooltipLine::new(
            format!("Sell price: {price}"),
            coin_color(sell_value),
        ));
    }

    TooltipCard {
        lines,
        border_color: title_color,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_info(name: &str) -> TooltipItemInfo {
        TooltipItemInfo {
            item_id: 1,
            name: name.to_string(),
            ..TooltipItemInfo::default()
        }
    }

    fn texts(card: &TooltipCard) -> Vec<&str> {
        card.lines.iter().map(|line| line.text.as_str()).collect()
    }

    #[test]
    fn rarity_colors_match_vanilla_palette() {
        let expected = [
            (-13, Color::rgb(0xFF, 0x28, 0x00)),
            (-12, Color::rgb(0xFF, 0x00, 0xFF)),
            (-11, Color::rgb(0xFF, 0xAF, 0x00)),
            (-1, Color::rgb(0x82, 0x82, 0x82)),
            (0, Color::rgb(0xFF, 0xFF, 0xFF)),
            (1, Color::rgb(0x96, 0x96, 0xFF)),
            (2, Color::rgb(0x96, 0xFF, 0x96)),
            (3, Color::rgb(0xFF, 0xC8, 0x96)),
            (4, Color::rgb(0xFF, 0x96, 0x96)),
            (5, Color::rgb(0xFF, 0x96, 0xFF)),
            (6, Color::rgb(0xD2, 0xA0, 0xFF)),
            (7, Color::rgb(0x96, 0xFF, 0x0A)),
            (8, Color::rgb(0xFF, 0xFF, 0x0A)),
            (9, Color::rgb(0x05, 0xC8, 0xFF)),
            (10, Color::rgb(0xFF, 0x28, 0x64)),
            (11, Color::rgb(0xB4, 0x28, 0xFF)),
        ];
        for (rarity, color) in expected {
            assert_eq!(rarity_color(rarity), color, "rarity {rarity}");
        }
        assert_eq!(rarity_color(12), Color::WHITE);
        assert_eq!(rarity_color(-2), Color::WHITE);
        assert_eq!(rarity_color(i8::MIN), Color::WHITE);
    }

    #[test]
    fn master_and_expert_rarities_animate_deterministically() {
        // Master starts at the static fiery orange-red and cycles over 120 ticks.
        assert_eq!(rarity_color_animated(-13, 0), rarity_color(-13));
        assert_eq!(rarity_color_animated(-13, 30), Color::rgb(255, 100, 12));
        assert_eq!(rarity_color_animated(-13, 60), Color::rgb(255, 160, 24));
        assert_eq!(rarity_color_animated(-13, 90), Color::rgb(255, 100, 12));
        assert_eq!(rarity_color_animated(-13, 120), rarity_color(-13));
        assert_ne!(rarity_color_animated(-13, 20), rarity_color(-13));

        // Expert cycles through the full hue wheel and starts/ends at magenta.
        assert_eq!(rarity_color_animated(-12, 0), Color::rgb(255, 0, 255));
        assert_eq!(rarity_color_animated(-12, 60), Color::rgb(255, 0, 0));
        assert_eq!(rarity_color_animated(-12, 120), Color::rgb(255, 255, 0));
        assert_eq!(rarity_color_animated(-12, 180), Color::rgb(0, 255, 0));
        assert_eq!(rarity_color_animated(-12, 240), Color::rgb(0, 255, 255));
        assert_eq!(rarity_color_animated(-12, 300), Color::rgb(0, 0, 255));
        assert_eq!(rarity_color_animated(-12, 330), Color::rgb(127, 0, 255));
        assert_eq!(rarity_color_animated(-12, 360), rarity_color(-12));

        // Static rarities ignore the tick.
        assert_eq!(rarity_color_animated(-11, 7), rarity_color(-11));
        assert_eq!(rarity_color_animated(5, 999), rarity_color(5));
        assert_eq!(rarity_color_animated(42, 12), Color::WHITE);
    }

    #[test]
    fn speed_labels_cover_all_boundaries() {
        assert_eq!(speed_label(0), "Insanely fast speed");
        assert_eq!(speed_label(8), "Insanely fast speed");
        assert_eq!(speed_label(9), "Very fast speed");
        assert_eq!(speed_label(20), "Very fast speed");
        assert_eq!(speed_label(21), "Fast speed");
        assert_eq!(speed_label(25), "Fast speed");
        assert_eq!(speed_label(26), "Average speed");
        assert_eq!(speed_label(30), "Average speed");
        assert_eq!(speed_label(31), "Slow speed");
        assert_eq!(speed_label(35), "Slow speed");
        assert_eq!(speed_label(36), "Very slow speed");
        assert_eq!(speed_label(45), "Very slow speed");
        assert_eq!(speed_label(46), "Extremely slow speed");
        assert_eq!(speed_label(55), "Extremely slow speed");
        assert_eq!(speed_label(56), "Snail speed");
        assert_eq!(speed_label(u16::MAX), "Snail speed");
    }

    #[test]
    fn knockback_labels_cover_all_boundaries() {
        assert_eq!(knockback_label(-1.0), "No knockback");
        assert_eq!(knockback_label(0.0), "No knockback");
        assert_eq!(knockback_label(1.5), "Extremely weak knockback");
        assert_eq!(knockback_label(1.6), "Very weak knockback");
        assert_eq!(knockback_label(3.0), "Very weak knockback");
        assert_eq!(knockback_label(3.1), "Weak knockback");
        assert_eq!(knockback_label(4.0), "Weak knockback");
        assert_eq!(knockback_label(4.1), "Average knockback");
        assert_eq!(knockback_label(6.0), "Average knockback");
        assert_eq!(knockback_label(6.1), "Strong knockback");
        assert_eq!(knockback_label(7.0), "Strong knockback");
        assert_eq!(knockback_label(7.1), "Very strong knockback");
        assert_eq!(knockback_label(9.0), "Very strong knockback");
        assert_eq!(knockback_label(9.1), "Extremely strong knockback");
        assert_eq!(knockback_label(11.0), "Extremely strong knockback");
        assert_eq!(knockback_label(11.1), "Insane knockback");
    }

    #[test]
    fn format_coins_omits_zero_denominations() {
        assert_eq!(format_coins(0), "0 copper");
        assert_eq!(format_coins(1), "1 copper");
        assert_eq!(format_coins(99), "99 copper");
        assert_eq!(format_coins(100), "1 silver");
        assert_eq!(format_coins(101), "1 silver 1 copper");
        assert_eq!(format_coins(10_000), "1 gold");
        assert_eq!(format_coins(10_101), "1 gold 1 silver 1 copper");
        assert_eq!(format_coins(1_000_000), "1 platinum");
        assert_eq!(
            format_coins(2_154_008),
            "2 platinum 15 gold 40 silver 8 copper"
        );
        assert_eq!(
            format_coins(1_010_101),
            "1 platinum 1 gold 1 silver 1 copper"
        );
        assert_eq!(
            format_coins(99_999_999),
            "99 platinum 99 gold 99 silver 99 copper"
        );
    }

    #[test]
    fn title_formats_prefix_and_stack_suffix() {
        let mut info = base_info("Terra Blade");
        info.rarity = 8;
        let card = build_item_tooltip(&info, 0);
        assert_eq!(texts(&card), vec!["Terra Blade"]);
        assert_eq!(card.lines[0].color, Color::rgb(0xFF, 0xFF, 0x0A));
        assert!(card.lines[0].is_title);

        info.prefix_name = Some("Unreal".to_string());
        info.stack = 5;
        let card = build_item_tooltip(&info, 0);
        assert_eq!(texts(&card), vec!["Unreal Terra Blade (5)"]);

        info.prefix_name = Some(String::new());
        info.stack = 1;
        let card = build_item_tooltip(&info, 0);
        assert_eq!(texts(&card), vec!["Terra Blade"]);

        info.prefix_name = None;
        info.stack = 2;
        let card = build_item_tooltip(&info, 0);
        assert_eq!(texts(&card), vec!["Terra Blade (2)"]);
    }

    #[test]
    fn card_uses_animated_rarity_color_for_title_and_border() {
        let expert = TooltipItemInfo {
            name: "Meowmere".to_string(),
            rarity: -12,
            ..TooltipItemInfo::default()
        };
        let card = build_item_tooltip(&expert, 60);
        assert_eq!(card.border_color, Color::rgb(255, 0, 0));
        assert_eq!(card.lines[0].color, Color::rgb(255, 0, 0));

        let master = TooltipItemInfo {
            name: "Terraprisma".to_string(),
            rarity: -13,
            ..TooltipItemInfo::default()
        };
        let card = build_item_tooltip(&master, 60);
        assert_eq!(card.border_color, Color::rgb(255, 160, 24));
        assert_eq!(card.lines[0].color, Color::rgb(255, 160, 24));

        let static_item = TooltipItemInfo {
            name: "Dirt Block".to_string(),
            rarity: 0,
            ..TooltipItemInfo::default()
        };
        let first = build_item_tooltip(&static_item, 0);
        let second = build_item_tooltip(&static_item, 999);
        assert_eq!(first, second);
        assert_eq!(first.border_color, Color::WHITE);
    }

    #[test]
    fn favorite_tag_follows_title_only_when_favorited() {
        let mut info = base_info("Torch");
        info.favorited = true;
        let card = build_item_tooltip(&info, 0);
        assert_eq!(texts(&card), vec!["Torch", "Favorite"]);
        assert!(!card.lines[1].is_title);
        assert_eq!(card.lines[1].color, FAVORITE_COLOR);

        info.favorited = false;
        let card = build_item_tooltip(&info, 0);
        assert_eq!(texts(&card), vec!["Torch"]);
    }

    #[test]
    fn weapon_tooltip_has_vanilla_line_ordering() {
        let info = TooltipItemInfo {
            item_id: 4,
            name: "Copper Broadsword".to_string(),
            stack: 3,
            prefix_name: Some("Legendary".to_string()),
            rarity: 1,
            damage: 42,
            damage_class: DamageClass::Melee,
            crit_chance: 4,
            use_time: 15,
            knockback: 5.0,
            favorited: true,
            flavor_lines: vec!["A fine blade.".to_string()],
            prefix_modifiers: vec![PrefixModifierLine {
                text: "+10% damage".to_string(),
                positive: true,
            }],
            value_copper: 10_000,
            ..TooltipItemInfo::default()
        };
        let card = build_item_tooltip(&info, 100);
        assert_eq!(
            texts(&card),
            vec![
                "Legendary Copper Broadsword (3)",
                "Favorite",
                "42 melee damage",
                "4% critical strike chance",
                "Very fast speed",
                "Average knockback",
                "A fine blade.",
                "+10% damage",
                "Sell price: 20 silver",
            ]
        );
        assert_eq!(card.border_color, Color::rgb(0x96, 0x96, 0xFF));
        assert_eq!(card.lines[0].color, Color::rgb(0x96, 0x96, 0xFF));
        assert!(card.lines[0].is_title);
        assert!(card.lines[1..].iter().all(|line| !line.is_title));
        assert_eq!(card.lines[2].color, Color::WHITE);
        assert_eq!(card.lines[3].color, Color::WHITE);
        assert_eq!(card.lines[4].color, Color::WHITE);
        assert_eq!(card.lines[5].color, Color::WHITE);
        assert_eq!(card.lines[6].color, Color::WHITE);
        assert_eq!(card.lines[7].color, PREFIX_POSITIVE_COLOR);
        assert_eq!(card.lines[8].color, COIN_SILVER_COLOR);
    }

    #[test]
    fn all_damage_classes_format_correctly() {
        let cases = [
            (DamageClass::None, "42 damage"),
            (DamageClass::Melee, "42 melee damage"),
            (DamageClass::Ranged, "42 ranged damage"),
            (DamageClass::Magic, "42 magic damage"),
            (DamageClass::Summon, "42 summon damage"),
            (DamageClass::Throwing, "42 throwing damage"),
        ];
        for (class, expected) in cases {
            let mut info = base_info("Weapon");
            info.damage = 42;
            info.damage_class = class;
            info.use_time = 10;
            info.knockback = 2.0;
            let card = build_item_tooltip(&info, 0);
            let lines = texts(&card);
            assert_eq!(lines[0], "Weapon");
            assert_eq!(lines[1], expected, "{class:?}");
            assert_eq!(lines[2], "Very fast speed");
            assert_eq!(lines[3], "Very weak knockback");
        }
    }

    #[test]
    fn tool_tooltip_lists_powers_and_tile_range_boost() {
        let info = TooltipItemInfo {
            name: "Laser Drill".to_string(),
            damage: 20,
            damage_class: DamageClass::Melee,
            crit_chance: 4,
            use_time: 8,
            knockback: 3.0,
            pick_power: 230,
            axe_power: 120,
            hammer_power: 90,
            tile_boost: 2,
            rarity: 7,
            ..TooltipItemInfo::default()
        };
        let card = build_item_tooltip(&info, 0);
        let lines = texts(&card);
        assert_eq!(
            lines,
            vec![
                "Laser Drill",
                "20 melee damage",
                "4% critical strike chance",
                "Insanely fast speed",
                "Very weak knockback",
                "230% pickaxe power",
                "120% axe power",
                "90% hammer power",
                "+2 range",
            ]
        );
        assert_eq!(card.border_color, Color::rgb(0x96, 0xFF, 0x0A));

        let negative_boost = TooltipItemInfo {
            name: "Cursed Tool".to_string(),
            pick_power: 50,
            tile_boost: -3,
            ..TooltipItemInfo::default()
        };
        let card = build_item_tooltip(&negative_boost, 0);
        assert_eq!(
            texts(&card),
            vec![
                "Cursed Tool",
                "No knockback",
                "50% pickaxe power",
                "-3 range",
            ]
        );
    }

    #[test]
    fn armor_tooltip_shows_defense_and_equipable_or_vanity() {
        let armor = TooltipItemInfo {
            name: "Copper Helmet".to_string(),
            defense: 12,
            equipable: true,
            rarity: 1,
            ..TooltipItemInfo::default()
        };
        let card = build_item_tooltip(&armor, 0);
        assert_eq!(
            texts(&card),
            vec!["Copper Helmet", "Equipable", "12 defense"]
        );

        let vanity = TooltipItemInfo {
            name: "Fancy Hat".to_string(),
            defense: 1,
            equipable: true,
            vanity: true,
            ..TooltipItemInfo::default()
        };
        let card = build_item_tooltip(&vanity, 0);
        assert_eq!(texts(&card), vec!["Fancy Hat", "Vanity item", "1 defense"]);
    }

    #[test]
    fn potion_tooltip_lists_restores_duration_and_consumable() {
        let info = TooltipItemInfo {
            name: "Healing Potion".to_string(),
            heal_life: 50,
            heal_mana: 20,
            mana_cost: 14,
            buff_duration_secs: 30,
            consumable: true,
            use_time: 17,
            ..TooltipItemInfo::default()
        };
        let card = build_item_tooltip(&info, 0);
        assert_eq!(
            texts(&card),
            vec![
                "Healing Potion",
                "Uses 14 mana",
                "Restores 50 life",
                "Restores 20 mana",
                "Duration: 30 seconds",
                "Consumable",
            ]
        );

        let single_second = TooltipItemInfo {
            name: "Quick Buff".to_string(),
            buff_duration_secs: 1,
            ..TooltipItemInfo::default()
        };
        let card = build_item_tooltip(&single_second, 0);
        assert_eq!(texts(&card), vec!["Quick Buff", "Duration: 1 second"]);
    }

    #[test]
    fn material_ammo_and_consumable_lines_keep_order() {
        let info = TooltipItemInfo {
            name: "Flaming Arrow".to_string(),
            consumable: true,
            ammo: true,
            material: true,
            ..TooltipItemInfo::default()
        };
        let card = build_item_tooltip(&info, 0);
        assert_eq!(
            texts(&card),
            vec!["Flaming Arrow", "Consumable", "Ammo", "Material"]
        );

        let material_only = TooltipItemInfo {
            name: "Gel".to_string(),
            material: true,
            ..TooltipItemInfo::default()
        };
        let card = build_item_tooltip(&material_only, 0);
        assert_eq!(texts(&card), vec!["Gel", "Material"]);
    }

    #[test]
    fn flavor_and_prefix_modifiers_have_expected_order_and_colors() {
        let info = TooltipItemInfo {
            name: "Blade".to_string(),
            prefix_name: Some("Godly".to_string()),
            rarity: 11,
            flavor_lines: vec!["Line one".to_string(), "Line two".to_string()],
            prefix_modifiers: vec![
                PrefixModifierLine {
                    text: "+15% damage".to_string(),
                    positive: true,
                },
                PrefixModifierLine {
                    text: "-10% speed".to_string(),
                    positive: false,
                },
            ],
            ..TooltipItemInfo::default()
        };
        let card = build_item_tooltip(&info, 0);
        assert_eq!(
            texts(&card),
            vec![
                "Godly Blade",
                "Line one",
                "Line two",
                "+15% damage",
                "-10% speed",
            ]
        );
        assert_eq!(card.lines[0].color, Color::rgb(0xB4, 0x28, 0xFF));
        assert_eq!(card.lines[1].color, Color::WHITE);
        assert_eq!(card.lines[2].color, Color::WHITE);
        assert_eq!(card.lines[3].color, Color::rgb(0x78, 0xBE, 0x78));
        assert_eq!(card.lines[4].color, Color::rgb(0xBE, 0x78, 0x78));
    }

    #[test]
    fn journey_research_progress_lines_and_color() {
        let mut info = base_info("Magic Mirror");
        info.value_copper = 100;
        info.journey_researched = Some((3, 10));
        let card = build_item_tooltip(&info, 0);
        assert_eq!(
            texts(&card),
            vec![
                "Magic Mirror",
                "Research 7 more to unlock",
                "Sell price: 20 copper",
            ]
        );
        let research_line = &card.lines[1];
        assert_eq!(research_line.color, Color::rgb(0xFF, 0x96, 0xFF));

        info.journey_researched = Some((10, 10));
        let card = build_item_tooltip(&info, 0);
        assert_eq!(card.lines[1].text, "Researched");

        info.journey_researched = Some((12, 10));
        let card = build_item_tooltip(&info, 0);
        assert_eq!(card.lines[1].text, "Researched");

        info.journey_researched = Some((0, 5));
        let card = build_item_tooltip(&info, 0);
        assert_eq!(card.lines[1].text, "Research 5 more to unlock");

        info.journey_researched = None;
        let card = build_item_tooltip(&info, 0);
        assert_eq!(texts(&card), vec!["Magic Mirror", "Sell price: 20 copper"]);
    }

    #[test]
    fn price_lines_use_buy_sell_rules_and_coin_colors() {
        let mut info = base_info("Magic Lamp");
        info.is_shop_item = true;
        info.value_copper = 2_154_008;
        let card = build_item_tooltip(&info, 0);
        let price = card.lines.last().unwrap();
        assert_eq!(
            price.text,
            "Buy price: 2 platinum 15 gold 40 silver 8 copper"
        );
        assert_eq!(price.color, COIN_PLATINUM_COLOR);

        info.is_shop_item = false;
        info.value_copper = 10_000;
        let card = build_item_tooltip(&info, 0);
        let price = card.lines.last().unwrap();
        assert_eq!(price.text, "Sell price: 20 silver");
        assert_eq!(price.color, COIN_SILVER_COLOR);

        info.value_copper = 50_000;
        let card = build_item_tooltip(&info, 0);
        let price = card.lines.last().unwrap();
        assert_eq!(price.text, "Sell price: 1 gold");
        assert_eq!(price.color, COIN_GOLD_COLOR);

        info.value_copper = 104;
        let card = build_item_tooltip(&info, 0);
        let price = card.lines.last().unwrap();
        assert_eq!(price.text, "Sell price: 20 copper");
        assert_eq!(price.color, COIN_COPPER_COLOR);

        info.value_copper = 0;
        let card = build_item_tooltip(&info, 0);
        assert_eq!(texts(&card), vec!["Magic Lamp"]);

        info.is_shop_item = true;
        let card = build_item_tooltip(&info, 0);
        let price = card.lines.last().unwrap();
        assert_eq!(price.text, "Buy price: 0 copper");
        assert_eq!(price.color, COIN_COPPER_COLOR);

        info.is_shop_item = false;
        info.value_copper = 4;
        let card = build_item_tooltip(&info, 0);
        let price = card.lines.last().unwrap();
        assert_eq!(price.text, "Sell price: 0 copper");
        assert_eq!(price.color, COIN_COPPER_COLOR);
    }

    #[test]
    fn minimal_item_tooltip_contains_only_its_title() {
        let info = base_info("Dirt Block");
        let card = build_item_tooltip(&info, 0);
        assert_eq!(
            card,
            TooltipCard {
                lines: vec![TooltipLine {
                    text: "Dirt Block".to_string(),
                    color: Color::WHITE,
                    is_title: true,
                }],
                border_color: Color::WHITE,
            }
        );
    }
}
