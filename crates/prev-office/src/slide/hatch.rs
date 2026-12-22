//! The preset patterns of `a:pattFill`, eight by eight pixels each.

/// The threshold of each pixel in an even spread of dots, from 0 to 63.
fn spread(x: u32, y: u32) -> u32 {
    let mut value = 0;
    for bit in 0..3 {
        let (a, b) = ((x >> bit) & 1, (y >> bit) & 1);
        value = value << 2 | ((a ^ b) << 1 | b);
    }
    value
}

/// Eight rows from the top, the leftmost pixel the high bit. An unknown name
/// gives a half tone.
pub fn rows(name: &str) -> [u8; 8] {
    // Drawn by hand: these follow no simple rule.
    match name {
        "wave" => return [0x00, 0x18, 0x25, 0xC0, 0x00, 0x18, 0x25, 0xC0],
        "zigZag" => return [0x81, 0x42, 0x24, 0x18, 0x81, 0x42, 0x24, 0x18],
        "weave" => return [0x88, 0x54, 0x22, 0x45, 0x88, 0x14, 0x22, 0x51],
        "plaid" => return [0xAA, 0x55, 0xAA, 0x55, 0xF0, 0xF0, 0xF0, 0xF0],
        "trellis" => return [0xFF, 0x66, 0xFF, 0x99, 0xFF, 0x66, 0xFF, 0x99],
        "divot" => return [0x00, 0x10, 0x08, 0x10, 0x00, 0x01, 0x80, 0x01],
        "shingle" => return [0x03, 0x84, 0x48, 0x30, 0x0C, 0x02, 0x01, 0x01],
        "sphere" => return [0x77, 0x89, 0x8F, 0x8F, 0x77, 0x98, 0xF8, 0xF8],
        "smConfetti" => return [0x80, 0x08, 0x40, 0x02, 0x10, 0x01, 0x20, 0x04],
        "lgConfetti" => return [0xB1, 0x30, 0x03, 0x1B, 0xD8, 0xC0, 0x0C, 0x8D],
        _ => {}
    }
    let inked = |x: u32, y: u32| -> bool {
        // Along lines that rise and lines that fall to the right.
        let (up, down) = (x + y, x + 8 - y);
        match name {
            "horz" => y == 0,
            "vert" => x == 0,
            "ltHorz" => y.is_multiple_of(4),
            "ltVert" => x.is_multiple_of(4),
            "dkHorz" => y % 4 < 2,
            "dkVert" => x % 4 < 2,
            "narHorz" => y.is_multiple_of(2),
            "narVert" => x.is_multiple_of(2),
            "dashHorz" => (y == 0 && x < 4) || (y == 4 && x >= 4),
            "dashVert" => (x == 0 && y < 4) || (x == 4 && y >= 4),
            "cross" | "lgGrid" => x == 0 || y == 0,
            "smGrid" => x.is_multiple_of(4) || y.is_multiple_of(4),
            "dotGrid" => (x == 0 && y.is_multiple_of(2)) || (y == 0 && x.is_multiple_of(2)),
            "upDiag" => up % 8 == 7,
            "ltUpDiag" => up % 4 == 3,
            "dkUpDiag" => up % 4 < 2,
            "wdUpDiag" => up % 8 < 3,
            "dashUpDiag" => up % 4 == 3 && y < 4,
            "dnDiag" => down.is_multiple_of(8),
            "ltDnDiag" => down.is_multiple_of(4),
            "dkDnDiag" => down % 4 < 2,
            "wdDnDiag" => down % 8 < 3,
            "dashDnDiag" => down.is_multiple_of(4) && y < 4,
            "diagCross" | "openDmnd" => up.is_multiple_of(8) || down.is_multiple_of(8),
            "dotDmnd" => (up.is_multiple_of(8) || down.is_multiple_of(8)) && x.is_multiple_of(2),
            "solidDmnd" => x.abs_diff(4) + y.abs_diff(4) < 4,
            "smCheck" => (x / 2 + y / 2).is_multiple_of(2),
            "lgCheck" => (x / 4 + y / 4).is_multiple_of(2),
            "horzBrick" => y.is_multiple_of(4) || (y < 4 && x == 0) || (y > 4 && x == 4),
            "diagBrick" => up % 8 == 7 || (down.is_multiple_of(8) && x >= 4),
            _ => {
                let percent = name
                    .strip_prefix("pct")
                    .and_then(|share| share.parse::<u32>().ok())
                    .unwrap_or(50);
                spread(x, y) * 100 < percent * 64
            }
        }
    };
    let mut rows = [0u8; 8];
    for (y, row) in (0..8).zip(rows.iter_mut()) {
        for x in 0..8 {
            *row = *row << 1 | u8::from(inked(x, y));
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentages_ink_their_share_evenly() {
        let ink = |name: &str| rows(name).iter().map(|row| row.count_ones()).sum::<u32>();
        assert_eq!(ink("pct50"), 32);
        assert_eq!(ink("pct25"), 16);
        assert_eq!(
            rows("pct50"),
            [0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55]
        );
        assert_eq!(rows("unknown"), rows("pct50"));
    }

    #[test]
    fn diagonals_lean_the_way_they_are_named() {
        assert_eq!(rows("upDiag")[0], 0x01);
        assert_eq!(rows("upDiag")[7], 0x80);
        assert_eq!(rows("dnDiag")[0], 0x80);
        assert_eq!(rows("dnDiag")[7], 0x01);
    }
}
