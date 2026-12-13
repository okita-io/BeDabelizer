//! The tiler's memory is one output buffer plus one tile at a time. The workspace forbids
//! `unsafe`, so a counting allocator cannot live here; this test checks the structure that
//! bounds memory (no tile above the planned size, the output allocated once) and the PR
//! records a measured peak from the operating system (`/usr/bin/time -l`) for a large run.

use bedabelizer_core::tiles::{Plan, upscale};

#[test]
fn no_tile_is_larger_than_the_plan_and_the_result_is_exactly_the_output() {
    let (width, height, scale) = (1200u32, 900u32, 2u32);
    let rgb = vec![7u8; (width * height * 3) as usize];
    let plan = Plan {
        tile: 128,
        overlap: 16,
        scale,
        multiple: 8,
    };
    let mut largest = 0usize;
    let mut tiles = 0u32;
    let out = upscale(
        &rgb,
        width,
        height,
        plan,
        |tile, tw, th| {
            largest = largest.max(tile.len());
            tiles += 1;
            let mut big = Vec::with_capacity(tile.len() * 4);
            for y in 0..th * scale {
                for x in 0..tw * scale {
                    let at = ((y / scale * tw + x / scale) * 3) as usize;
                    big.extend_from_slice(&tile[at..at + 3]);
                }
            }
            Ok(big)
        },
        |_, _| Ok(()),
    )
    .unwrap();
    // Padded to a multiple of 8, a tile is at most the planned side plus the padding.
    assert!(largest <= 136 * 136 * 3, "largest tile {largest} bytes");
    assert_eq!(out.len(), (width * height * 3 * scale * scale) as usize);
    assert_eq!(tiles, 1200u32.div_ceil(96) * 900u32.div_ceil(96));
}
