//! What is struck or plucked: keys, plucks, bells, and what is made for an
//! arpeggio.

use super::super::board::{dest, source};
use super::super::filters::Kind;
use super::super::params::{knob, side, turns, Module};
use super::super::rack;
use super::words::*;
use super::Add;

pub fn write(add: Add<'_>) {
    keys(&mut |a, b, c| add(3, a, b, c));
    plucks(&mut |a, b, c| add(4, a, b, c));
    bells(&mut |a, b, c| add(5, a, b, c));
    arps(&mut |a, b, c| add(6, a, b, c));
}

fn keys(add: &mut dyn FnMut(&'static str, f32, fn(&mut Sound))) {
    add("Tin Piano", 9.0, |s| {
        s.osc(1).table("Struck", 0.05).copies(2, 5.0, 0.5);
        s.osc(2).stack(14.0, 0.12).level(0.25).phase(0.0);
        s.env(1, struck(3.2))
            .env(2, struck(0.9))
            .env(3, struck(0.12));
        s.slot(env_of(2), own_of(1, Module::Table, 0), -0.05);
        s.slot(source::VELOCITY, filter_of(1, dest::CUTOFF), 0.16);
        s.slot(env_of(3), osc_of(2, dest::LEVEL), 0.3);
        s.filter(1, Kind::Low12, 2_200.0, 0.0)
            .track(1, 0.6)
            .opens(2, 1, 1.2);
        s.reverb(1, 0.9, 0.14);
    });
    add("Felt and Glass", 3.2, |s| {
        s.osc(1).table("Glass", 0.15).level(0.45);
        s.osc(2).table("Soft saw", 0.12);
        s.env(1, struck(2.6)).env(2, struck(0.7));
        s.slot(env_of(2), own_of(1, Module::Table, 0), 0.2);
        s.filter(1, Kind::Low12, 1_500.0, 0.1)
            .track(1, 0.7)
            .opens(2, 1, 1.4);
        s.slot(source::VELOCITY, filter_of(1, dest::CUTOFF), 0.12);
        s.chorus(1.6, 0.3).reverb(2, 1.8, 0.2);
    });
    add("Small Hours", 4.0, |s| {
        s.osc(1).stack(1.0, 0.24).phase(0.0);
        s.osc(2).stack(7.0, 0.1).level(0.3).phase(0.0);
        s.env(1, struck(2.8))
            .env(2, struck(0.8))
            .env(3, struck(0.2));
        s.slot(env_of(2), own_of(1, Module::Stack, 0), 0.2);
        s.via(source::VELOCITY, 0.0);
        s.slot(env_of(3), own_of(2, Module::Stack, 0), 0.25);
        s.lfo(1, SINE, 4.6).slot(lfo_of(1), dest::PAN, 0.35);
        s.of_lfo(1, turns::RUNS, 1.0);
        s.chorus(1.8, 0.35);
    });
    add("Church of Wire", 4.1, |s| {
        s.osc(1)
            .table("Fifths and octaves", 0.35)
            .copies(2, 4.0, 0.7);
        s.osc(2).table("Pipes", 0.6).semis(12).level(0.4);
        s.env(1, adsr(0.012, 0.3, 0.95, 0.12));
        s.lfo(1, SINE, 5.8)
            .slot(lfo_of(1), own_of(1, Module::Table, 0), 0.06);
        s.slot(source::WHEEL, own_of(1, Module::Table, 0), 0.6);
        s.chorus(2.4, 0.4).reverb(2, 2.4, 0.22);
    });
    add("Bakelite", -1.7, |s| {
        s.osc(1).bent(1, 0.3, 0.0).copies(2, 5.0, 0.5).phase(0.0);
        s.osc(2).bent(0, 0.2, 0.3).semis(12).level(0.35).phase(0.0);
        s.env(1, struck(2.4)).env(2, struck(0.7));
        s.slot(env_of(2), own_of(1, Module::Bent, 0), 0.35);
        s.slot(env_of(2), own_of(2, Module::Bent, 1), 0.3)
            .via(source::VELOCITY, 0.0);
        s.slot(source::VELOCITY, own_of(1, Module::Bent, 0), 0.15);
        s.chorus(1.4, 0.3).reverb(1, 0.8, 0.12);
    });
    add("Reed Box", 3.4, |s| {
        s.osc(1)
            .table("Reed", 0.45)
            .copies(3, 9.0, 0.4)
            .apart("Even");
        s.osc(2).analog(1.0, 0.3, 0.0).semis(-12).level(0.35);
        s.env(1, adsr(0.03, 0.2, 0.9, 0.09));
        s.filter(1, Kind::Peak, 1_300.0, 0.3);
        s.slot(source::PRESSURE, dest::VIBRATO, 0.15);
        s.reverb(1, 0.7, 0.12);
    });
    add("One Finger", 11.2, |s| {
        s.osc(1)
            .analog(0.667, 0.5, 0.0)
            .copies(5, 6.0, 0.8)
            .apart("Minor ninth");
        s.osc(2).table("Soft square", 0.4).semis(-12).level(0.4);
        s.env(1, adsr(0.002, 0.5, 0.35, 0.18)).env(2, struck(0.45));
        s.filter(1, Kind::Ladder, 900.0, 0.2)
            .track(1, 0.4)
            .opens(2, 1, 2.6);
        s.slot(source::VELOCITY, filter_of(1, dest::CUTOFF), 0.12);
        s.chorus(1.6, 0.3)
            .delay("1/8.", 0.35, 0.18)
            .reverb(2, 1.8, 0.18);
    });
    add("Six Drawbars", 0.0, |s| {
        s.osc(1)
            .table("Sine powers", 0.0)
            .copies(6, 0.0, 0.4)
            .apart("Harmonics")
            .set(knob::BLEND, 0.6);
        s.osc(2).table("Sine powers", 0.0).semis(-12).level(0.5);
        s.env(1, adsr(0.004, 0.1, 1.0, 0.05));
        // A key that clicks.
        s.noise(0.4, 0.0).env(2, struck(0.02));
        s.slot(env_of(2), dest::NOISE_LEVEL, 0.3);
        s.lfo(1, SINE, 6.4).slide(lfo_of(1), dest::PITCH, 0.08);
        s.chorus(1.2, 0.35)
            .distort(2, 1.5, 0.0, 0.3)
            .reverb(1, 1.0, 0.15);
    });
}

fn plucks(add: &mut dyn FnMut(&'static str, f32, fn(&mut Sound))) {
    add("Nylon Ghost", -7.3, |s| {
        s.osc(1).pluck(0.5, 0.7, 0.5, 0.22);
        s.osc(2).table("Glass", 0.4).level(0.25);
        s.env(1, rings(3.0)).env(2, struck(0.35));
        s.slot(env_of(2), osc_of(2, dest::LEVEL), 0.25);
        s.slot(source::VELOCITY, own_of(1, Module::Pluck, 0), 0.2);
        s.reverb(2, 2.2, 0.24);
    });
    add("Sugar Snap", 9.5, |s| {
        s.osc(1).table("Opening", 0.3).copies(7, 16.0, 0.9);
        s.env(1, struck(0.8)).env(2, struck(0.3));
        s.slot(env_of(2), own_of(1, Module::Table, 0), 0.6);
        s.slot(source::VELOCITY, own_of(1, Module::Table, 0), 0.15);
        s.delay("1/8.", 0.4, 0.22).reverb(3, 1.4, 0.18);
    });
    add("Cold Steel", -2.1, |s| {
        s.osc(1)
            .pluck(0.85, 0.75, 0.95, 0.08)
            .set(knob::STIFF, 0.35);
        s.osc(2)
            .pluck(0.8, 0.75, 0.9, 0.12)
            .cents(5.0)
            .level(0.6)
            .pan(0.4);
        s.osc(1).pan(-0.3);
        s.env(1, rings(3.6));
        s.filter(1, Kind::High12, 160.0, 0.0)
            .filter(2, Kind::High12, 160.0, 0.0);
        s.chorus(1.4, 0.3).reverb(3, 1.8, 0.2);
    });
    add("Drip", 9.0, |s| {
        s.osc(1).table("Burst", 0.2).warp("Bend", -0.4);
        s.env(1, struck(0.5)).env(2, struck(0.1));
        s.slide(env_of(2), osc_of(1, dest::OSC_PITCH), 9.0);
        s.slot(env_of(2), own_of(1, Module::Table, 1), 0.4);
        s.slot(source::CHANCE, own_of(1, Module::Table, 0), 0.3);
        s.delay("1/8T", 0.55, 0.3).reverb(2, 2.8, 0.25);
    });
    add("Paper Harp", 1.1, |s| {
        s.osc(1).harmonics(24.0, 0.45, 0.35, 0.02).phase(0.0);
        s.osc(2).noise(0, 0.7, 0.5, 0.5).level(0.3);
        s.env(1, struck(1.6))
            .env(2, struck(0.06))
            .env(3, struck(0.6));
        s.set(super::super::params::osc(1, knob::LEVEL), 0.0);
        s.slot(env_of(2), osc_of(2, dest::LEVEL), 0.35);
        s.slot(env_of(3), own_of(1, Module::Harmonics, 1), 0.25);
        s.reverb(2, 1.9, 0.22);
    });
    add("Folding Chair", 1.1, |s| {
        s.osc(1).formula(
            "A sine that folds",
            "sin(0.25 * sin(x) * (1 + 7 * t))",
            24,
            0.1,
        );
        s.osc(1).copies(2, 6.0, 0.6);
        s.env(1, struck(1.3)).env(2, struck(0.5));
        s.slot(env_of(2), own_of(1, Module::Table, 0), 0.55)
            .via(source::VELOCITY, 0.0);
        s.filter(1, Kind::High12, 90.0, 0.0);
        s.delay("1/8.", 0.38, 0.18).reverb(1, 1.1, 0.16);
    });
    add("Fold Pluck", 3.9, |s| {
        s.osc(1).table("Sine", 0.0).copies(3, 8.0, 0.8);
        s.filter(1, Kind::Fold, 1_000.0, 0.2)
            .drive(1, 0.15)
            .filter(2, Kind::Low24, 1_800.0, 0.2);
        s.set(super::super::params::SERIES, 1.0).track(2, 0.6);
        s.env(1, struck(1.1)).env(2, struck(0.4));
        s.slot(env_of(2), filter_of(1, dest::DRIVE), 0.5)
            .opens(2, 2, 2.0);
        s.delay("1/4", 0.35, 0.2);
    });
    add("Pebbles", 6.1, |s| {
        s.osc(1)
            .table("Glass", 0.4)
            .cloud(0.45, 0.4, 0.28)
            .scatter("Octaves up", 0.35)
            .copies(2, 4.0, 1.0);
        s.osc(2).table("Sine powers", 0.1).level(0.5);
        s.env(1, rings(1.6)).env(2, struck(0.4));
        s.slot(env_of(2), own_of(1, Module::Cloud, 0), 0.4);
        s.delay("1/8.", 0.45, 0.25).reverb(2, 2.6, 0.25);
    });
}

fn bells(add: &mut dyn FnMut(&'static str, f32, fn(&mut Sound))) {
    add("Frost Bells", 2.2, |s| {
        s.osc(1).table("Bells", 0.3);
        s.osc(2).stack(3.5, 0.3).semis(12).level(0.5);
        s.env(1, rings(4.5)).env(2, rings(2.0));
        s.slot(env_of(2), own_of(2, Module::Stack, 0), 0.25);
        s.slot(env_of(2), own_of(1, Module::Table, 0), 0.3);
        s.reverb(2, 3.6, 0.32);
    });
    add("Ringing Bowl", -1.5, |s| {
        s.osc(1).harmonics(9.0, 0.6, 0.0, 0.55);
        s.osc(2)
            .harmonics(6.0, 0.55, 0.0, 0.57)
            .cents(4.0)
            .level(0.6);
        s.env(1, rings(6.0));
        s.lfo(1, SINE, 0.7)
            .slot(lfo_of(1), osc_of(2, dest::LEVEL), 0.25);
        s.slot(source::VELOCITY, own_of(1, Module::Harmonics, 1), 0.15);
        s.reverb(2, 4.0, 0.3);
    });
    add("Broken Chimes", 7.8, |s| {
        s.osc(1).table("Sine", 0.0);
        s.osc(2).table("Sine", 0.0).semis(17).cents(38.0).unheard();
        s.slot(out_of(2), ring_of(1), 0.8);
        s.osc(3).stack(5.4, 0.18).semis(12).level(0.3);
        s.env(1, rings(3.4));
        s.slot(source::TURN, dest::PAN, 0.5);
        s.delay("1/8.", 0.45, 0.25).reverb(2, 3.0, 0.3);
    });
    add("Clay Pots", -1.8, |s| {
        s.osc(1).pluck(0.45, 0.35, 0.6, 0.35).set(knob::STIFF, 0.75);
        s.osc(2).table("Knock", 0.7).level(0.35);
        s.env(1, struck(0.9)).env(2, struck(0.08));
        s.slide(env_of(2), osc_of(2, dest::OSC_PITCH), 7.0);
        s.reverb(1, 0.8, 0.22);
    });
    add("Music Room", 0.4, |s| {
        s.osc(1).stack(4.0, 0.16).second(1, 9.0, 0.08).phase(0.0);
        s.osc(2).stack(11.0, 0.14).semis(12).level(0.35).phase(0.0);
        s.env(1, struck(1.9)).env(2, struck(0.25));
        s.slot(env_of(2), own_of(1, Module::Stack, 0), 0.25);
        s.slot(env_of(2), own_of(2, Module::Stack, 0), 0.2);
        s.reverb(1, 1.2, 0.2);
    });
}

fn arps(add: &mut dyn FnMut(&'static str, f32, fn(&mut Sound))) {
    add("Even Steps", 9.0, |s| {
        s.osc(1).analog(0.667, 0.5, 0.0).copies(3, 10.0, 0.7);
        s.osc(2).analog(1.0, 0.4, 0.0).semis(12).level(0.4);
        s.filter(1, Kind::Ota24, 700.0, 0.45).track(1, 0.6);
        s.env(1, struck(0.6)).env(2, struck(0.28)).opens(2, 1, 2.8);
        s.slot(source::TURN, filter_of(1, dest::CUTOFF), 0.06);
        s.slot(source::TURN, dest::PAN, 0.3);
        s.delay("1/8.", 0.4, 0.2);
    });
    add("Glint", 8.0, |s| {
        s.osc(1).table("Synced triangle", 0.15).copies(2, 6.0, 0.8);
        s.env(1, struck(0.5)).env(2, struck(0.22));
        s.slot(env_of(2), own_of(1, Module::Table, 0), 0.5);
        s.slot(source::CHANCE, own_of(1, Module::Table, 0), 0.12);
        s.filter(1, Kind::High12, 220.0, 0.1);
        s.delay("1/8", 0.5, 0.25).reverb(3, 1.6, 0.2);
    });
    add("Patchwork", 7.6, |s| {
        s.osc(1).table("Broken", 0.0);
        s.osc(2).table("Square waves", 0.3).semis(12).level(0.4);
        s.env(1, struck(0.45)).env(2, struck(0.2));
        s.lfo(1, CHANCE, 9.0).of_lfo(1, turns::RUNS, 0.0);
        s.slot(source::CHANCE, own_of(1, Module::Table, 0), 0.5);
        s.slot(source::CHANCE, own_of(2, Module::Table, 0), 0.5);
        s.filter(1, Kind::CombUp, 600.0, 0.5)
            .of_filter(1, side::MIX, 0.5)
            .track(1, 1.0);
        s.delay("1/16.", 0.45, 0.22);
    });
    add("Neon Gate", 8.9, |s| {
        s.osc(1).table("Two saws", 0.3).copies(6, 15.0, 1.0);
        s.drawn(
            1,
            &[
                b(0.0, 1.0, 0.4),
                p(0.2, 0.0),
                p(0.25, 0.0),
                b(0.25, 0.8, 0.4),
                p(0.45, 0.0),
                p(0.5, 0.0),
                b(0.5, 1.0, 0.2),
                p(0.72, 0.1),
                p(0.75, 0.1),
                b(0.75, 0.6, 0.6),
                p(0.95, 0.0),
                p(1.0, 0.0),
            ],
        );
        s.synced(1, 0, "1/2")
            .of_lfo(1, turns::GOES, 1.0)
            .of_lfo(1, turns::RUNS, 1.0);
        s.osc(1).level(0.12);
        s.slot(lfo_of(1), osc_of(1, dest::LEVEL), 0.8);
        s.slide(lfo_of(1), filter_of(1, dest::CUTOFF), 1.6);
        s.filter(1, Kind::Low24, 1_800.0, 0.3);
        s.env(1, adsr(0.002, 0.3, 1.0, 0.2))
            .distort(1, 3.0, 0.1, 0.8)
            .reverb(2, 2.2, 0.22);
    });
    add("Zip Tie", 6.9, |s| {
        s.osc(1).bent(2, 0.45, 0.2).copies(3, 8.0, 0.8);
        s.env(1, struck(0.5)).env(2, struck(0.16));
        s.slot(env_of(2), own_of(1, Module::Bent, 1), 0.6);
        s.slot(source::TURN, own_of(1, Module::Bent, 0), 0.12)
            .slot(source::TURN, dest::PAN, 0.4);
        s.delay("1/16", 0.45, 0.2).reverb(3, 1.2, 0.15);
    });
    add("Quick Silver", 4.5, |s| {
        s.osc(1).bent(4, 0.35, 0.45).phase(0.0);
        s.osc(2).bent(0, 0.4, 0.2).semis(-12).level(0.5);
        s.env(1, struck(0.55)).env(2, struck(0.18));
        s.slot(env_of(2), own_of(1, Module::Bent, 1), 0.4);
        s.slot(env_of(2), own_of(1, Module::Bent, 0), 0.4);
        s.slot(source::VELOCITY, own_of(1, Module::Bent, 1), 0.2);
        s.unit(rack::at::DELAY)
            .knob(0, 1.0)
            .knob(1, 5.0)
            .knob(3, 1.0)
            .knob(4, 0.4)
            .knob(9, 0.2);
    });
    add("Sevenths", 11.4, |s| {
        s.osc(1)
            .table("Opening", 0.35)
            .copies(4, 5.0, 0.9)
            .apart("Major seventh");
        s.env(1, struck(0.5)).env(2, struck(0.18));
        s.slot(env_of(2), own_of(1, Module::Table, 0), 0.4);
        s.slot(source::TURN, own_of(1, Module::Table, 0), 0.08);
        s.filter(1, Kind::Low12, 5_000.0, 0.1);
        s.delay("1/8.", 0.45, 0.28).reverb(2, 2.0, 0.2);
    });
}
