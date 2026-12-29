//! Basses, and what growls and talks.

use super::super::board::{dest, source};
use super::super::filters::Kind;
use super::super::params::{self, hiss, knob, side, turns, Module};
use super::super::rack;
use super::words::*;
use super::Add;

pub fn write(add: Add<'_>) {
    basses(&mut |a, b, c| add(0, a, b, c));
    growls(&mut |a, b, c| add(1, a, b, c));
}

fn basses(add: &mut dyn FnMut(&'static str, f32, fn(&mut Sound))) {
    add("Round Bottom", 1.0, |s| {
        s.osc(1).table("Round to growl", 0.15).phase(0.0);
        s.sub(0, -1, 0.7).sub_past();
        s.filter(1, Kind::Low24, 420.0, 0.15).track(1, 0.4);
        s.env(1, adsr(0.002, 0.5, 0.8, 0.09));
        s.env(2, adsr(0.001, 0.22, 0.0, 0.1)).opens(2, 1, 2.2);
        s.slot(env_of(2), own_of(1, Module::Table, 0), 0.35)
            .legato(0.03);
    });
    add("Undertow", 2.4, |s| {
        s.osc(1).table("Two of them", 0.4).copies(5, 14.0, 0.6);
        s.osc(2)
            .analog(0.667, 0.5, 0.0)
            .semis(-12)
            .level(0.7)
            .phase(0.0);
        s.filter(1, Kind::Ladder, 300.0, 0.25)
            .drive(1, 0.35)
            .track(1, 0.3);
        s.env(1, adsr(0.004, 0.6, 0.85, 0.12));
        s.env(2, adsr(0.002, 0.7, 0.2, 0.2)).opens(2, 1, 2.6);
        s.slot(source::VELOCITY, filter_of(1, dest::CUTOFF), 0.1);
    });
    add("Rubber Floor", 11.7, |s| {
        s.osc(1).table("Rubber", 0.3).warp("Bend", 0.3).phase(0.0);
        s.sub(0, -1, 0.55).sub_past();
        s.filter(1, Kind::Ota24, 500.0, 0.45).track(1, 0.5);
        s.env(1, adsr(0.002, 0.35, 0.55, 0.07));
        s.env(2, struck(0.45)).opens(2, 1, 2.4);
        s.slot(env_of(2), own_of(1, Module::Table, 1), -0.3)
            .legato(0.05);
    });
    add("Folded Steel", 10.8, |s| {
        s.osc(1).table("Folded triangle", 0.25).phase(0.0);
        s.osc(2).stack(1.0, 0.0).unheard().phase(0.0);
        s.sub(0, -1, 0.34).sub_past();
        s.filter(1, Kind::DiodeLadder, 1_500.0, 0.3)
            .drive(1, 0.5)
            .track(1, 0.4);
        s.env(1, adsr(0.002, 0.4, 0.7, 0.08));
        s.env(2, struck(0.6)).opens(2, 1, 1.8);
        let position = own_of(1, Module::Table, 0);
        s.swells(env_of(2), out_of(2), position, [0.35, 0.75]);
        s.distort(1, 2.0, 0.0, 0.7);
    });
    add("Sixteen Below", 6.1, |s| {
        s.osc(1)
            .analog(0.667, 0.5, 0.0)
            .copies(3, 9.0, 0.3)
            .level(0.7);
        s.osc(2).analog(1.0, 0.35, 0.0).semis(-12).level(0.65);
        s.filter(1, Kind::Cem, 260.0, 0.35)
            .drive(1, 0.2)
            .track(1, 0.35);
        s.env(1, adsr(0.003, 0.45, 0.7, 0.1));
        s.env(2, adsr(0.001, 0.3, 0.1, 0.15)).opens(2, 1, 3.0);
        s.slot(lfo_of(1), own_of(2, Module::Analog, 1), 0.12)
            .lfo(1, TRIANGLE, 0.4);
        s.set(super::super::params::DRIFT, 0.4);
    });
    add("Deep Coil", 0.1, |s| {
        s.osc(1)
            .stack(1.0, 0.42)
            .phase(0.0)
            .set(knob::FEEDBACK, 0.25);
        s.osc(2).stack(3.0, 0.2).level(0.4).phase(0.0);
        s.env(1, adsr(0.002, 0.6, 0.6, 0.1));
        s.env(2, struck(0.5));
        s.slot(env_of(2), own_of(1, Module::Stack, 0), 0.3);
        s.slot(env_of(2), own_of(2, Module::Stack, 0), 0.35);
        s.slot(source::VELOCITY, own_of(1, Module::Stack, 0), 0.1);
        s.distort(2, 2.5, -0.2, 0.6);
    });
    add("Tar Pit", 1.1, |s| {
        s.osc(1).table("Tar", 0.55).copies(2, 8.0, 0.4).phase(0.0);
        s.sub(3, -1, 0.35);
        s.filter(1, Kind::Ssm, 380.0, 0.4)
            .drive(1, 0.5)
            .track(1, 0.3);
        s.env(1, adsr(0.005, 0.8, 0.8, 0.15));
        s.env(2, adsr(0.08, 0.6, 0.3, 0.2)).opens(2, 1, 2.0);
        s.legato(0.06);
    });
    add("Bar Room Upright", -6.4, |s| {
        s.osc(1).pluck(0.38, 0.62, 0.35, 0.28);
        s.osc(2).table("Knock", 0.5).level(0.35).phase(0.0);
        s.filter(2, Kind::Low12, 700.0, 0.1);
        s.osc(2).to(1.0);
        s.env(1, struck(2.2));
        s.env(2, struck(0.12)).opens(2, 2, 2.0);
        s.slot(source::VELOCITY, own_of(1, Module::Pluck, 0), 0.15);
        s.reverb(1, 0.5, 0.08);
    });
    add("Clockwork Acid", 10.0, |s| {
        s.osc(1).analog(0.667, 0.5, 0.0).phase(0.0);
        s.filter(1, Kind::DiodeLadder, 240.0, 0.82)
            .drive(1, 0.45)
            .track(1, 0.3);
        s.of_filter(1, side::LEVEL, 9.0);
        s.env(1, adsr(0.001, 0.4, 0.5, 0.04));
        s.env(2, struck(0.32)).opens(2, 1, 3.2);
        s.slot(source::VELOCITY, filter_of(1, dest::CUTOFF), 0.14);
        s.distort(3, 2.6, 0.1, 0.5).legato(0.045);
    });
    add("Wet Cement", 4.1, |s| {
        s.osc(1).table("Soft saw", 0.45).phase(0.0);
        s.sub(0, -1, 0.5).sub_past();
        s.filter(1, Kind::Ssm, 600.0, 0.35)
            .drive(1, 0.3)
            .track(1, 0.4);
        s.env(1, adsr(0.002, 0.5, 0.75, 0.09)).env(2, struck(0.5));
        s.opens(2, 1, 1.8)
            .swells(env_of(2), source::SUB, phase_of(1), [0.3, 0.89])
            .slot(source::VELOCITY, phase_of(1), 0.4)
            .via(source::SUB, 0.0)
            .legato(0.04);
    });
    add("Hollow Log", 4.8, |s| {
        s.osc(1).table("Hollow", 0.5).phase(0.0).warp("Pinch", 0.15);
        s.sub(1, -1, 0.4).sub_past();
        s.filter(1, Kind::Low12, 900.0, 0.2).track(1, 0.5);
        s.env(1, struck(1.0));
        s.env(2, struck(0.25)).opens(2, 1, 1.5);
        s.slot(env_of(2), own_of(1, Module::Table, 0), -0.4);
    });
    add("Low Tide", 4.3, |s| {
        s.osc(1)
            .table("Soft saw", 0.7)
            .warp("Contrast", -0.35)
            .again("Tilt", -0.25)
            .copies(2, 6.0, 0.3);
        s.sub(0, -1, 0.5).sub_past();
        // From bright to dark as it dies away.
        s.env(1, adsr(0.002, 0.7, 0.5, 0.12)).env(2, struck(0.6));
        s.slot(env_of(2), own_of(1, Module::Table, 2), 0.3);
        s.slot(source::WHEEL, own_of(1, Module::Table, 2), 0.25);
        s.filter(1, Kind::Ladder, 1_600.0, 0.2).drive(1, 0.3);
        s.legato(0.03);
    });
}

fn growls(add: &mut dyn FnMut(&'static str, f32, fn(&mut Sound))) {
    add("Gravel Mouth", 7.5, |s| {
        s.osc(1)
            .table("Throat", 0.2)
            .copies(3, 10.0, 0.5)
            .warp("Sync", 0.15);
        s.sub(0, 0, 0.6).sub_past();
        s.filter(1, Kind::Vowel, 700.0, 0.6);
        s.env(1, adsr(0.004, 0.5, 0.9, 0.09));
        s.synced(1, TRIANGLE, "1/4");
        s.slot(lfo_of(1), own_of(1, Module::Table, 0), 0.4);
        s.slot(lfo_of(1), filter_of(1, dest::CUTOFF), 0.12);
        s.distort(1, 3.5, 0.1, 0.7).legato(0.04);
    });
    add("Sheet Metal", 1.8, |s| {
        s.osc(1).table("Scraped", 0.4).phase(0.0);
        s.osc(2)
            .analog(0.667, 0.5, 0.0)
            .semis(-12)
            .unheard()
            .phase(0.0);
        s.sub(0, -1, 0.55).sub_past();
        s.filter(1, Kind::Notch, 225.0, 0.4);
        s.env(1, adsr(0.003, 0.4, 0.9, 0.08));
        s.synced(1, SINE, "1/8T").of_lfo(1, turns::GOES, 1.0);
        s.swells(lfo_of(1), out_of(2), phase_of(1), [0.12, 0.72])
            .slot(lfo_of(1), filter_of(1, dest::CUTOFF), 0.4);
        s.distort(3, 2.8, 0.0, 0.6).legato(0.03);
    });
    add("Yes It Talks", 6.7, |s| {
        s.osc(1).table("Talk box", 0.1).copies(2, 6.0, 0.4);
        s.sub(3, -1, 0.3);
        s.filter(1, Kind::Low12, 5_000.0, 0.1);
        s.env(1, adsr(0.01, 0.3, 1.0, 0.1));
        s.env(2, adsr(0.12, 0.5, 0.2, 0.2));
        s.slot(env_of(2), own_of(1, Module::Table, 0), 0.75);
        s.slot(source::WHEEL, own_of(1, Module::Table, 0), 0.8);
        s.phaser(0.3, 60.0, 30.0).legato(0.05);
    });
    add("Half Time", 0.8, |s| {
        s.osc(1).table("Synced pulse", 0.2).copies(5, 12.0, 0.7);
        s.osc(2).table("Broken", 0.4).level(0.5).semis(-12);
        s.sub(0, -1, 0.6).sub_past();
        s.filter(1, Kind::Ladder, 220.0, 0.35).drive(1, 0.4);
        s.drawn(
            1,
            &[
                b(0.0, 0.0, -0.4),
                b(0.22, 1.0, 0.3),
                p(0.5, 0.15),
                b(0.5, 0.0, -0.3),
                p(0.62, 0.8),
                b(0.75, 0.1, 0.4),
                p(0.88, 0.9),
                p(1.0, 0.0),
            ],
        );
        s.synced(1, 0, "1 bar").of_lfo(1, turns::GOES, 1.0);
        s.slide(lfo_of(1), filter_of(1, dest::CUTOFF), 4.2);
        s.slot(lfo_of(1), own_of(1, Module::Table, 0), 0.4);
        s.env(1, adsr(0.004, 0.4, 1.0, 0.1))
            .distort(1, 3.0, 0.0, 0.5)
            .legato(0.03);
    });
    add("Switchyard", 3.6, |s| {
        s.osc(1).table("Exclusive or", 0.3).copies(2, 7.0, 0.5);
        s.osc(2).table("Bits", 0.5).semis(-12).level(0.6);
        s.sub(0, -1, 0.5).sub_past();
        s.drawn(1, &steps(&[0.1, 0.8, 0.35, 1.0, 0.0, 0.6, 0.45, 0.9]));
        s.synced(1, 0, "1 bar")
            .of_lfo(1, turns::GOES, 1.0)
            .of_lfo(1, turns::SMOOTH, 0.008);
        s.slot(lfo_of(1), own_of(1, Module::Table, 0), 0.7);
        s.slide(lfo_of(1), filter_of(1, dest::CUTOFF), 3.0);
        s.filter(1, Kind::Low24, 700.0, 0.4).drive(1, 0.3);
        s.env(1, adsr(0.002, 0.3, 1.0, 0.06)).legato(0.0);
    });
    add("Whispering Wire", 9.0, |s| {
        s.osc(1).table("Whisper to shout", 0.2).copies(3, 9.0, 0.8);
        s.osc(2).noise(0, 0.6, 0.75, 0.5).level(0.35);
        s.env(1, adsr(0.05, 0.6, 0.8, 0.25));
        s.lfo(1, WANDER, 1.6)
            .slot(lfo_of(1), own_of(1, Module::Table, 0), 0.3);
        s.slot(source::PRESSURE, own_of(1, Module::Table, 0), 0.5);
        s.filter(1, Kind::Band12, 1_400.0, 0.2)
            .of_filter(1, side::MIX, 0.5)
            .of_filter(1, side::LEVEL, 5.0);
        s.reverb(3, 1.6, 0.2).delay("1/8.", 0.35, 0.15);
    });
    add("Sandpaper", 3.0, |s| {
        s.osc(1).table("Tar", 0.35).copies(3, 9.0, 0.5);
        // Dark, and not heard itself.
        s.set(params::NOISE + hiss::COLOUR, 0.1).slide(
            source::NOISE,
            filter_of(1, dest::CUTOFF),
            1.0,
        );
        s.sub(0, -1, 0.55).sub_past();
        s.filter(1, Kind::Low24, 800.0, 0.55)
            .drive(1, 0.3)
            .track(1, 0.3);
        s.env(1, adsr(0.004, 0.5, 0.9, 0.1)).synced(1, SINE, "1/4T");
        s.slide(lfo_of(1), filter_of(1, dest::CUTOFF), 1.4);
        s.swells(source::WHEEL, source::NOISE, phase_of(1), [0.1, 0.7])
            .legato(0.03);
        s.distort(1, 2.6, 0.0, 0.5);
    });
    add("Bent Speaker", -3.9, |s| {
        s.osc(1).analog(1.0, 0.25, 0.0).phase(0.0);
        s.osc(2).noise(1, 0.5, 0.2, 0.62).unheard();
        s.slot(out_of(2), frequency_of(1), 0.16)
            .slide(out_of(1), filter_of(1, dest::CUTOFF), 0.6);
        s.sub(0, -1, 0.5).sub_past();
        s.filter(1, Kind::KeyLow, 900.0, 0.5).drive(1, 0.6);
        s.env(1, adsr(0.002, 0.5, 0.85, 0.09));
        s.synced(1, 5, "1/8")
            .slot(lfo_of(1), filter_of(1, dest::CUTOFF), 0.12);
        s.unit(rack::at::DISTORTION)
            .knob(0, 4.0)
            .knob(1, 2.2)
            .knob(4, 0.4);
        s.legato(0.02);
    });
}
