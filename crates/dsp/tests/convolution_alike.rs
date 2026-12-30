//! **A place is the same place on every machine**, to the last bit: whichever
//! C library there is, and however wide the processor's registers are.

use applause_dsp_shared as _;

use applause_dsp::effects::convolution::params::{param as p, Bands};
use applause_dsp::effects::convolution::shape::{decay, Picture, Sound, BANDS};
use applause_dsp::effects::convolution::spaces;

/// All the bits of it in one number (FNV-1a).
fn bits<'a>(of: impl IntoIterator<Item = &'a f32>) -> u64 {
    of.into_iter().fold(0xcbf2_9ce4_8422_2325, |h, x| {
        (h ^ u64::from(x.to_bits())).wrapping_mul(0x0100_0000_01b3)
    })
}

/// One of everything they are made by. A number here is another when a place is
/// made otherwise, which is fine if it was meant; if it was not, and this fails
/// on one machine only, something in there asks the system for a sine: see
/// `effects/convolution/alike.rs`.
#[test]
fn the_places_are_the_same_everywhere() {
    let known = [
        ("Medium Hall", 0x7790_9acf_e9e1_eac3),
        ("Bright Plate", 0x631c_ec93_379d_47a3),
        ("Spring Tank", 0x1b9f_a573_f559_7918),
        ("Forest", 0x3bfa_5cdf_5335_71fe),
        ("Canyon", 0xae38_3849_f165_9eec),
        ("Gated", 0x05fd_fa05_f04e_6a40),
        ("Open Strings", 0xbee7_8b22_0065_fbab),
        ("Glass", 0x68bc_cc75_e7f7_c6d6),
        ("Guitar 1x12, Centre", 0x451d_9f3d_4622_5912),
    ];
    let made = known.map(|(name, _)| {
        let space = spaces::called(name).unwrap();
        (name, bits(space.make().sides.iter().flatten()))
    });
    assert_eq!(made, known, "\n{made:#x?}\n");
}

#[test]
fn and_so_is_what_is_done_to_them_and_the_picture() {
    let Sound { mut sides, rate } = spaces::called("Spring Tank").unwrap().make();
    let was = Picture::of(&sides, rate, 240).times().0;
    let bands = Bands::read(|id| match id {
        p::LOW => 1.5,
        p::HIGH => 0.5,
        p::LOW_AT => 250.0,
        p::HIGH_AT => 4_000.0,
        _ => 0.8,
    });
    let then = bands.of(&was);
    decay(&mut sides, rate, &was, &then, &[f32::MAX; BANDS]);
    let picture = Picture::of(&sides, rate, 240);
    let made = [
        bits(was.iter().chain(&then)),
        bits(sides.iter().flatten()),
        bits(
            picture
                .columns
                .iter()
                .flatten()
                .chain(&[picture.loudness()]),
        ),
    ];
    assert_eq!(
        made,
        [
            0x8ea0_83ca_73b5_7f31,
            0x8bc6_7395_d8c4_8056,
            0x6e82_21b8_176c_c3a8
        ],
        "\n{made:#x?}\n"
    );
}
