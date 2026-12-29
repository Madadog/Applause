//! What is held: leads, strings and brass, pads, drones, and what is no
//! instrument at all.

use super::super::board::{dest, source};
use super::super::filters::Kind;
use super::super::params::{self, knob, side, turns, Module};
use super::super::rack;
use super::words::*;
use super::Add;

pub fn write(add: Add<'_>) {
    leads(&mut |a, b, c| add(2, a, b, c));
    blown(&mut |a, b, c| add(7, a, b, c));
    pads(&mut |a, b, c| add(8, a, b, c));
    drones(&mut |a, b, c| add(9, a, b, c));
    effects(&mut |a, b, c| add(10, a, b, c));
}

fn leads(add: &mut dyn FnMut(&'static str, f32, fn(&mut Sound))) {
    add("Seven Suns", 6.8, |s| {
        s.osc(1).analog(0.667, 0.5, 0.0).copies(7, 24.0, 0.9);
        s.osc(2)
            .analog(0.667, 0.5, 0.0)
            .copies(5, 15.0, 0.7)
            .semis(12)
            .level(0.45);
        s.osc(3).analog(1.0, 0.5, 0.0).semis(-12).level(0.35);
        s.filter(1, Kind::Low12, 7_000.0, 0.1).track(1, 0.4);
        s.env(1, adsr(0.004, 0.4, 0.85, 0.16));
        s.slot(source::WHEEL, filter_of(1, dest::CUTOFF), -0.3);
        s.delay("1/4", 0.35, 0.18).reverb(2, 2.4, 0.2);
    });
    add("Torn Sync", 3.5, |s| {
        s.osc(1).analog(0.667, 0.5, 0.35).copies(2, 9.0, 0.6);
        s.osc(2).analog(1.0, 0.4, 0.0).semis(-12).level(0.35);
        s.env(1, adsr(0.003, 0.5, 0.8, 0.12))
            .env(2, adsr(0.004, 0.8, 0.25, 0.2));
        s.slot(env_of(2), own_of(1, Module::Analog, 2), 0.5);
        s.slot(source::WHEEL, own_of(1, Module::Analog, 2), 0.3);
        s.filter(1, Kind::Ladder, 6_000.0, 0.15).drive(1, 0.3);
        s.legato(0.05).delay("1/8.", 0.3, 0.16).vibrato(0.0, 5.6);
    });
    add("Copper Whistle", 5.5, |s| {
        s.osc(1).table("Sine powers", 0.25);
        s.osc(2).noise(0, 0.6, 0.85, 0.5).level(0.3);
        s.env(1, adsr(0.03, 0.3, 0.9, 0.12)).env(2, struck(0.12));
        s.slide(env_of(2), dest::PITCH, -1.2);
        s.vibrato(0.18, 5.2).slot(source::WHEEL, dest::VIBRATO, 0.3);
        s.legato(0.07).reverb(2, 2.0, 0.2);
    });
    add("Razor Wing", 5.6, |s| {
        s.osc(1)
            .table("Opening with a peak", 0.4)
            .copies(3, 12.0, 0.6)
            .level(1.0);
        s.osc(2).table("Saw to square", 0.6).semis(-12).unheard();
        s.slot(out_of(2), own_of(1, Module::Table, 1), 0.175);
        s.osc(1).warp("Ripple", 0.12).again("Pinch", 0.1);
        s.env(1, adsr(0.003, 0.4, 0.85, 0.1))
            .env(2, adsr(0.01, 0.6, 0.3, 0.2));
        s.slot(env_of(2), own_of(1, Module::Table, 0), 0.35);
        s.distort(2, 3.0, 0.1, 0.6)
            .legato(0.04)
            .delay("1/8.", 0.3, 0.15);
    });
    add("Paper Moon", 9.0, |s| {
        s.osc(1).analog(0.33, 0.5, 0.0).copies(2, 5.0, 0.4);
        s.osc(2).table("Soft square", 0.4).semis(12).level(0.25);
        s.env(1, adsr(0.02, 0.3, 0.9, 0.18));
        s.filter(1, Kind::Ssm, 2_600.0, 0.2).track(1, 0.6);
        s.vibrato(0.12, 5.0)
            .legato(0.09)
            .chorus(1.5, 0.3)
            .reverb(3, 1.6, 0.2);
    });
    add("Screamer", -3.5, |s| {
        s.osc(1).analog(0.667, 0.5, 0.0).copies(2, 7.0, 0.3);
        s.slot(out_of(1), phase_of(1), 0.22);
        s.filter(1, Kind::KeyLow, 1_800.0, 0.75)
            .drive(1, 0.7)
            .track(1, 0.8);
        s.slide(out_of(1), filter_of(1, dest::CUTOFF), 0.45);
        s.env(1, adsr(0.002, 0.3, 0.9, 0.08))
            .env(2, adsr(0.02, 0.4, 0.4, 0.2))
            .opens(2, 1, 1.4);
        s.distort(2, 4.0, -0.1, 0.8)
            .legato(0.05)
            .delay("1/4", 0.3, 0.14);
        s.slot(source::WHEEL, dest::VIBRATO, 0.35);
    });
    add("Climbing Vine", 9.1, |s| {
        s.osc(1).formula(
            "A formant that climbs",
            "sin((1 + 15 * t) * x) * (1 - x) ^ 2",
            24,
            0.25,
        );
        s.osc(1).copies(2, 6.0, 0.4);
        s.osc(2).analog(0.667, 0.5, 0.0).semis(-12).level(0.3);
        s.env(1, adsr(0.006, 0.4, 0.85, 0.12))
            .env(2, adsr(0.03, 0.7, 0.3, 0.2).bent(0.4, 0.3));
        s.slot(env_of(2), own_of(1, Module::Table, 0), 0.4)
            .via(source::VELOCITY, 0.0);
        s.slot(source::WHEEL, own_of(1, Module::Table, 0), 0.5);
        s.filter(1, Kind::Low12, 6_500.0, 0.0);
        s.legato(0.06)
            .delay("1/8.", 0.32, 0.16)
            .reverb(3, 1.4, 0.14);
    });
    add("Toy Laser", 7.0, |s| {
        s.osc(1).table("Bits", 0.6).phase(0.0);
        s.env(1, adsr(0.001, 0.25, 0.6, 0.06)).env(2, struck(0.07));
        s.slide(env_of(2), dest::PITCH, 12.0);
        s.lfo(1, 5, 6.0)
            .of_lfo(1, turns::DELAY, 0.25)
            .slide(lfo_of(1), dest::PITCH, 0.2);
        s.filter(1, Kind::Crush, 9_000.0, 0.2)
            .of_filter(1, side::MIX, 0.6);
        s.mono(0.0).delay("1/8", 0.35, 0.18);
    });
}

fn blown(add: &mut dyn FnMut(&'static str, f32, fn(&mut Sound))) {
    add("Rosin", 4.3, |s| {
        s.osc(1).table("Bowed", 0.4).copies(6, 13.0, 0.9);
        s.osc(2)
            .table("Bowed", 0.7)
            .copies(4, 10.0, 0.7)
            .semis(-12)
            .level(0.4);
        s.env(1, adsr(0.16, 0.4, 0.9, 0.3));
        s.lfo(1, SINE, 5.4)
            .of_lfo(1, turns::FADE, 0.6)
            .slide(lfo_of(1), dest::PITCH, 0.1);
        s.filter(1, Kind::Low12, 4_200.0, 0.0).slot(
            source::VELOCITY,
            filter_of(1, dest::CUTOFF),
            0.12,
        );
        s.set(params::DRIFT, 0.4).reverb(2, 2.4, 0.26);
    });
    add("Slow Bows", 4.6, |s| {
        s.osc(1).analog(0.6, 0.5, 0.0).copies(9, 19.0, 1.0);
        s.osc(2)
            .table("Bowed", 0.3)
            .copies(4, 9.0, 0.6)
            .semis(12)
            .level(0.3);
        s.env(1, adsr(0.7, 0.8, 0.9, 0.9));
        s.filter(1, Kind::Low12, 2_600.0, 0.05).track(1, 0.4);
        s.lfo(1, WANDER, 0.6)
            .slot(lfo_of(1), filter_of(1, dest::CUTOFF), 0.05);
        s.set(params::DRIFT, 0.5)
            .chorus(2.0, 0.3)
            .reverb(2, 3.2, 0.3);
    });
    add("Brass Section", 4.8, |s| {
        s.osc(1).table("Brass", 0.2).copies(4, 11.0, 0.7);
        s.osc(2).table("Brass", 0.35).semis(-12).level(0.45);
        s.env(1, adsr(0.035, 0.3, 0.85, 0.14))
            .env(2, adsr(0.07, 0.45, 0.45, 0.15));
        s.slot(env_of(2), own_of(1, Module::Table, 0), 0.4)
            .via(source::VELOCITY, 0.0);
        s.slot(env_of(2), own_of(2, Module::Table, 0), 0.35);
        s.env(3, struck(0.09)).slide(env_of(3), dest::PITCH, -0.6);
        s.set(params::DRIFT, 0.3).reverb(1, 1.1, 0.16);
    });
    add("Tin Horns", 1.9, |s| {
        s.osc(1).analog(0.667, 0.5, 0.0).copies(3, 10.0, 0.6);
        s.osc(2).analog(1.0, 0.3, 0.0).level(0.5);
        s.filter(1, Kind::Cem, 500.0, 0.2)
            .drive(1, 0.25)
            .track(1, 0.5);
        s.env(1, adsr(0.02, 0.3, 0.9, 0.12))
            .env(2, adsr(0.05, 0.5, 0.45, 0.14))
            .opens(2, 1, 3.0);
        s.slot(source::VELOCITY, filter_of(1, dest::CUTOFF), 0.12);
        s.chorus(1.8, 0.3).reverb(3, 1.3, 0.16);
    });
    add("Second Wind", 6.1, |s| {
        s.osc(1).table("Bowed", 0.25).copies(5, 11.0, 0.8);
        s.osc(2)
            .table("Reed", 0.5)
            .copies(3, 8.0, 0.9)
            .semis(12)
            .level(0.0);
        s.env(1, adsr(0.22, 0.6, 0.85, 0.5).bent(0.3, 0.4));
        s.env(2, adsr(0.9, 0.5, 1.0, 0.6).after(0.6));
        s.slot(env_of(2), osc_of(2, dest::LEVEL), 0.45);
        s.slot(env_of(2), effect(rack::own(rack::at::REVERB, 7)), 0.15);
        s.filter(1, Kind::Low12, 3_400.0, 0.0).track(1, 0.3);
        s.set(params::DRIFT, 0.4)
            .vibrato(0.07, 5.1)
            .reverb(2, 3.0, 0.2);
    });
    add("Breath Pipe", 2.4, |s| {
        s.osc(1).pluck(0.55, 0.8, 0.3, 0.5).set(knob::BLOW, 0.55);
        s.osc(2).table("Pipes", 0.1).level(0.5);
        s.osc(3).noise(0, 0.55, 0.8, 0.5).level(0.25);
        s.env(1, adsr(0.05, 0.3, 0.9, 0.2));
        s.slot(source::PRESSURE, osc_of(3, dest::LEVEL), 0.4);
        s.vibrato(0.08, 4.8).reverb(2, 2.2, 0.25);
    });
}

fn pads(add: &mut dyn FnMut(&'static str, f32, fn(&mut Sound))) {
    add("Slow Aurora", 7.4, |s| {
        s.osc(1).table("Swirl", 0.2).copies(6, 14.0, 1.0).fan(0.4);
        s.osc(2)
            .table("Slow drift", 0.5)
            .copies(4, 9.0, 0.8)
            .semis(12)
            .level(0.4);
        s.env(1, adsr(1.0, 1.0, 0.9, 1.6));
        s.lfo(1, WANDER, 0.13)
            .slot(lfo_of(1), own_of(1, Module::Table, 0), 0.35);
        s.lfo(2, SINE, 0.09)
            .slot(lfo_of(2), own_of(2, Module::Table, 0), 0.4);
        s.filter(1, Kind::Low12, 3_200.0, 0.1)
            .slot(lfo_of(2), filter_of(1, dest::CUTOFF), 0.08);
        s.chorus(2.4, 0.35).reverb(2, 4.5, 0.38);
    });
    add("Warm Snow", 7.1, |s| {
        s.osc(1).analog(0.62, 0.5, 0.0).copies(7, 16.0, 1.0);
        s.osc(2)
            .table("Soft saw", 0.3)
            .copies(3, 7.0, 0.6)
            .semis(-12)
            .level(0.5);
        s.noise(-0.3, 0.12);
        s.filter(1, Kind::Ota24, 1_100.0, 0.15).track(1, 0.4);
        s.env(1, adsr(0.6, 1.0, 0.85, 1.2))
            .env(2, adsr(1.2, 2.0, 0.4, 1.0))
            .opens(2, 1, 1.2);
        s.set(params::DRIFT, 0.5)
            .chorus(2.6, 0.4)
            .reverb(2, 3.4, 0.3);
    });
    add("Choir of Glass", 5.3, |s| {
        s.osc(1).table("Choir", 0.1).copies(6, 12.0, 0.9).fan(0.15);
        s.osc(2)
            .table("Glass", 0.3)
            .semis(12)
            .level(0.25)
            .copies(2, 5.0, 1.0);
        s.env(1, adsr(0.45, 0.8, 0.9, 0.9));
        s.lfo(1, WANDER, 0.25)
            .slot(lfo_of(1), own_of(1, Module::Table, 0), 0.4);
        s.vibrato(0.08, 4.9).set(params::DRIFT, 0.4);
        s.reverb(2, 4.0, 0.36);
    });
    add("Half Awake", -1.1, |s| {
        s.osc(1)
            .harmonics(40.0, 0.5, -0.2, 0.0)
            .copies(4, 8.0, 0.9)
            .formant(0.3, 0.6);
        s.osc(2).harmonics(18.0, 0.4, 0.6, 0.0).semis(7).level(0.3);
        s.env(1, adsr(0.9, 1.0, 0.9, 1.3));
        s.lfo(1, SINE, 0.11)
            .slot(lfo_of(1), own_of(1, Module::Harmonics, 0), 0.3);
        s.lfo(2, WANDER, 0.3)
            .slot(lfo_of(2), own_of(1, Module::Harmonics, 2), 0.2);
        s.phaser(0.15, 70.0, 35.0).reverb(2, 4.2, 0.34);
    });
    add("Tide Table", 9.3, |s| {
        s.osc(1).table("Closing in", 0.6).copies(5, 11.0, 1.0);
        s.osc(2).noise(0, 0.4, 0.6, 0.5).level(0.3).to(1.0);
        s.filter(1, Kind::Phaser8, 900.0, 0.5)
            .filter(2, Kind::Band12, 900.0, 0.4);
        s.of_filter(1, side::LEVEL, 5.0)
            .of_filter(2, side::LEVEL, 5.0);
        s.env(1, adsr(1.2, 1.0, 0.9, 1.8));
        s.lfo(1, SINE, 0.12).slot(lfo_of(1), dest::CUTOFFS, 0.14);
        s.slot(lfo_of(1), osc_of(2, dest::LEVEL), 0.25);
        s.slot(lfo_of(1), own_of(1, Module::Table, 0), -0.3);
        s.reverb(2, 5.0, 0.36);
    });
    add("Velvet Static", 6.6, |s| {
        s.osc(1).table("Clouds", 0.25).copies(6, 13.0, 1.0).fan(0.3);
        s.osc(2).noise(2, 0.5, 0.5, 0.3).level(0.25).past(1.0);
        s.filter(1, Kind::Ladder, 1_600.0, 0.1).track(1, 0.3);
        s.env(1, adsr(0.7, 1.0, 0.85, 1.4));
        s.lfo(1, WANDER, 0.2)
            .slot(lfo_of(1), own_of(1, Module::Table, 0), 0.3);
        s.distort(1, 2.0, -0.2, 0.4)
            .chorus(2.2, 0.3)
            .reverb(3, 3.2, 0.3);
    });
    add("Lung", 1.9, |s| {
        s.osc(1).table("Comb", 0.3).copies(4, 10.0, 0.9);
        s.osc(2)
            .analog(0.5, 0.5, 0.0)
            .semis(-12)
            .level(0.4)
            .copies(2, 6.0, 0.5);
        s.drawn(
            1,
            &[
                b(0.0, 0.1, -0.4),
                b(0.42, 1.0, 0.2),
                p(0.5, 0.95),
                b(0.5, 0.95, 0.5),
                p(1.0, 0.1),
            ],
        );
        s.synced(1, 0, "2 bars")
            .of_lfo(1, turns::GOES, 1.0)
            .of_lfo(1, turns::RUNS, 1.0);
        s.slide(lfo_of(1), filter_of(1, dest::CUTOFF), 2.6);
        s.slot(lfo_of(1), own_of(1, Module::Table, 0), 0.5);
        s.filter(1, Kind::Low24, 700.0, 0.2);
        s.env(1, adsr(0.5, 1.0, 0.95, 1.2)).reverb(2, 3.6, 0.3);
    });
    add("Night Bus", 6.9, |s| {
        s.osc(1)
            .table("Fifths and octaves", 0.2)
            .copies(4, 9.0, 0.8);
        s.osc(2).stack(2.0, 0.2).level(0.4).copies(2, 6.0, 1.0);
        s.env(1, adsr(0.25, 0.9, 0.8, 0.8))
            .env(2, adsr(0.8, 1.6, 0.3, 0.8));
        s.slot(env_of(2), own_of(2, Module::Stack, 0), 0.2);
        s.filter(1, Kind::Low12, 2_000.0, 0.1);
        s.chorus(2.8, 0.45)
            .delay("1/4.", 0.35, 0.16)
            .reverb(2, 2.8, 0.26);
    });
    add("Weather Slowly", 6.3, |s| {
        s.osc(1)
            .table("Slow drift", 0.3)
            .cloud(0.3, 0.35, 0.85)
            .scatter("Out of tune", 0.25)
            .copies(4, 8.0, 1.0);
        s.osc(2).table("Soft saw", 0.2).semis(-12).level(0.35);
        s.env(1, adsr(0.7, 1.0, 0.9, 1.8));
        s.lfo(1, WANDER, 0.1)
            .slot(lfo_of(1), own_of(1, Module::Cloud, 0), 0.4);
        s.slot(source::WHEEL, own_of(1, Module::Cloud, 1), 0.6);
        s.filter(1, Kind::Low12, 3_600.0, 0.05);
        s.reverb(2, 4.5, 0.35);
    });
    add("Choir in Fog", 9.5, |s| {
        s.osc(1)
            .table("Choir", 0.3)
            .cloud(0.3, 0.3, 0.75)
            .scatter("Octaves", 0.3)
            .copies(4, 9.0, 1.0);
        s.env(1, adsr(0.4, 1.0, 0.9, 1.4));
        s.lfo(1, SINE, 0.07)
            .slot(lfo_of(1), own_of(1, Module::Cloud, 0), 0.35);
        s.vibrato(0.06, 4.8).chorus(2.2, 0.3).reverb(2, 5.0, 0.4);
    });
}

fn drones(add: &mut dyn FnMut(&'static str, f32, fn(&mut Sound))) {
    add("Engine Room", 5.1, |s| {
        s.osc(1).table("Tar", 0.5).semis(-12).copies(3, 6.0, 0.8);
        s.osc(2).noise(1, 0.35, 0.4, 0.4).level(0.4).to(1.0);
        s.osc(3).stack(1.5, 0.3).semis(-24).level(0.5);
        s.filter(1, Kind::CombUp, 59.4, 0.6)
            .filter(2, Kind::Band12, 264.0, 0.5);
        s.env(1, adsr(1.5, 1.0, 1.0, 2.0));
        s.lfo(1, WANDER, 0.3).of_lfo(1, turns::GOES, 1.0);
        s.slot(lfo_of(1), dest::CUTOFFS, 0.12);
        s.swells(lfo_of(1), out_of(3), phase_of(1), [-0.15, 0.65])
            .reverb(2, 5.0, 0.3);
    });
    add("Glacier", 7.4, |s| {
        s.osc(1)
            .table("Slow drift", 0.3)
            .copies(8, 7.0, 1.0)
            .fan(0.8);
        s.osc(2)
            .table("Peaks", 0.4)
            .copies(4, 5.0, 1.0)
            .semis(12)
            .level(0.3)
            .fan(0.5);
        s.env(1, adsr(2.0, 1.0, 1.0, 3.0));
        s.lfo(1, WANDER, 0.07)
            .slot(lfo_of(1), own_of(1, Module::Table, 0), 0.5);
        s.lfo(2, WANDER, 0.11)
            .slot(lfo_of(2), own_of(2, Module::Table, 0), 0.5);
        s.osc(1).warp("Smear", 0.35);
        s.reverb(2, 9.0, 0.45);
    });
    add("Number Station", 6.1, |s| {
        s.osc(1).table("Machine speech", 0.3);
        s.osc(2).noise(3, 0.5, 0.4, 0.35).level(0.3);
        s.drawn(
            1,
            &steps(&[0.0, 0.6, 0.2, 0.9, 0.4, 0.1, 0.7, 0.3, 1.0, 0.5, 0.15, 0.8]),
        );
        s.lfo(1, 0, 0.45).of_lfo(1, turns::GOES, 1.0);
        s.slot(lfo_of(1), own_of(1, Module::Table, 0), 0.7);
        s.filter(1, Kind::Band24, 1_500.0, 0.25)
            .filter(2, Kind::Off, 1_000.0, 0.0);
        s.env(1, adsr(0.3, 0.5, 1.0, 0.8));
        s.distort(3, 3.0, 0.2, 0.5)
            .delay("1/2", 0.3, 0.25)
            .reverb(3, 2.6, 0.25);
    });
    add("Beehive", 10.6, |s| {
        s.osc(1).analog(0.667, 0.5, 0.0).copies(16, 38.0, 1.0);
        s.osc(2).analog(0.667, 0.5, 0.0).unheard().semis(-24);
        s.slot(out_of(2), osc_of(1, dest::LEVEL), 0.24);
        s.filter(1, Kind::Band12, 900.0, 0.3);
        s.lfo(1, WANDER, 0.8)
            .slot(lfo_of(1), filter_of(1, dest::CUTOFF), 0.1);
        s.slot(lfo_of(1), osc_of(1, dest::DETUNE), 0.2);
        s.env(1, adsr(0.8, 1.0, 1.0, 1.2)).reverb(2, 3.0, 0.25);
    });
    add("Radio Weather", 4.5, |s| {
        s.osc(1).formula(
            "Two saws parting",
            "0.5 * saw(x) + 0.5 * saw(x + t / 2)",
            16,
            0.3,
        );
        s.osc(1).copies(5, 12.0, 1.0).warp("Disperse", 0.4);
        s.osc(2).noise(2, 0.6, 0.6, 0.55).level(0.45).past(0.6);
        s.env(1, adsr(1.2, 1.0, 1.0, 2.0));
        s.lfo(1, SINE, 0.08)
            .slot(lfo_of(1), own_of(1, Module::Table, 1), 0.5);
        s.lfo(2, WANDER, 0.2)
            .slot(lfo_of(2), own_of(1, Module::Table, 0), 0.6);
        s.filter(1, Kind::Low12, 2_400.0, 0.2).reverb(2, 6.0, 0.38);
    });
    add("Dust on the Needle", 6.1, |s| {
        s.osc(1)
            .table("Bowed", 0.5)
            .cloud(0.5, 1.0, 0.12)
            .scatter("Fifths", 0.4)
            .copies(3, 14.0, 1.0);
        s.osc(2).noise(2, 0.45, 0.2, 0.35).level(0.2);
        s.env(1, adsr(0.3, 1.0, 1.0, 1.6));
        // From rough to smooth and back.
        s.lfo(1, WANDER, 0.17)
            .slot(lfo_of(1), own_of(1, Module::Cloud, 2), 0.35);
        s.filter(1, Kind::Low24, 2_400.0, 0.2);
        s.lfo(2, SINE, 0.06)
            .slide(lfo_of(2), filter_of(1, dest::CUTOFF), 1.0);
        s.delay("1/4", 0.5, 0.25).reverb(2, 5.0, 0.4);
    });
}

fn effects(add: &mut dyn FnMut(&'static str, f32, fn(&mut Sound))) {
    add("Going Up", 5.4, |s| {
        s.osc(1).analog(0.667, 0.5, 0.0).copies(9, 30.0, 1.0);
        s.noise(0.2, 0.4);
        s.lfo(1, 3, 0.25)
            .of_lfo(1, turns::GOES, 1.0)
            .of_lfo(1, turns::RUNS, 2.0);
        s.slide(lfo_of(1), dest::PITCH, 24.0)
            .slide(lfo_of(1), filter_of(1, dest::CUTOFF), 5.0);
        s.filter(1, Kind::Low24, 300.0, 0.15);
        s.distort(1, 2.0, 0.0, 0.6);
        s.env(1, adsr(0.6, 0.5, 1.0, 0.4)).reverb(2, 3.0, 0.3);
    });
    add("Falling Lift", 8.7, |s| {
        s.osc(1).table("Synced saw", 0.5).copies(2, 14.0, 1.0);
        s.env(1, adsr(0.002, 3.0, 0.0, 0.5))
            .env(2, adsr(0.001, 2.6, 0.0, 0.5));
        s.slide(env_of(2), dest::PITCH, 36.0);
        s.slot(env_of(2), own_of(1, Module::Table, 0), 0.4);
        s.osc(1).semis(-24);
        s.delay("1/16T", 0.6, 0.25).reverb(2, 3.6, 0.3);
    });
    add("Static Kick", 6.4, |s| {
        s.osc(1).table("Sine", 0.0).phase(0.0).semis(-24);
        s.osc(2).noise(0, 0.6, 0.2, 0.5).level(0.0).past(1.0);
        s.env(1, struck(0.55))
            .env(2, struck(0.09))
            .env(3, struck(0.03));
        s.slide(env_of(2), osc_of(1, dest::OSC_PITCH), 40.0);
        s.slot(env_of(3), osc_of(2, dest::LEVEL), 0.6);
        s.distort(1, 3.0, 0.0, 0.7);
    });
    add("Paper Snare", 11.0, |s| {
        s.osc(1).table("Sine", 0.0).phase(0.0).semis(-5);
        s.osc(2).noise(0, 0.62, 0.25, 0.5).level(0.9);
        s.osc(3).noise(1, 0.7, 0.0, 0.8).level(0.4);
        s.env(1, struck(0.28)).env(2, struck(0.05));
        s.slide(env_of(2), osc_of(1, dest::OSC_PITCH), 14.0);
        s.filter(1, Kind::High12, 170.0, 0.2).reverb(1, 0.5, 0.15);
    });
    add("Dial Tone Rain", 8.1, |s| {
        s.osc(1).table("Shift register", 0.4);
        s.lfo(1, CHANCE, 11.0)
            .slide(lfo_of(1), osc_of(1, dest::OSC_PITCH), 19.0);
        s.lfo(2, CHANCE, 7.0)
            .slot(lfo_of(2), own_of(1, Module::Table, 0), 0.5);
        s.lfo(3, CHANCE, 13.0).slot(lfo_of(3), dest::PAN, 0.9);
        s.of_filter(1, side::LEVEL, 7.0);
        s.filter(1, Kind::Band12, 2_000.0, 0.5)
            .slot(lfo_of(2), filter_of(1, dest::CUTOFF), 0.15);
        s.env(1, adsr(0.02, 0.5, 0.9, 0.5))
            .delay("1/8T", 0.6, 0.35)
            .reverb(2, 3.0, 0.3);
    });
    add("Upside Down Room", 7.2, |s| {
        s.osc(1)
            .table("Chirps", 0.3)
            .copies(3, 9.0, 1.0)
            .warp("Lean", 0.3);
        s.env(1, struck(2.4)).lfo(1, WANDER, 0.5);
        s.slot(lfo_of(1), own_of(1, Module::Table, 0), 0.5);
        // The room first, and then it is driven and turned round.
        s.reverb(2, 5.0, 0.7)
            .distort(4, 3.0, -0.3, 0.8)
            .phaser(0.2, 80.0, 60.0);
        s.unit(rack::at::REVERB).place(1);
        s.unit(rack::at::DISTORTION).place(2);
        s.unit(rack::at::PHASER).place(3);
        s.slot(lfo_of(1), effect(rack::own(rack::at::DISTORTION, 1)), 0.4);
    });
    add("Ring Around", 7.2, |s| {
        s.osc(1).table("Two saws", 0.5).copies(3, 10.0, 0.8);
        s.osc(2)
            .table("Sine", 0.0)
            .unheard()
            .set(knob::FOLLOWS, 0.0);
        s.slot(out_of(2), ring_of(1), 1.0);
        s.lfo(1, SINE, 0.21)
            .slide(lfo_of(1), osc_of(2, dest::OSC_PITCH), 24.0);
        s.env(1, adsr(0.1, 0.5, 1.0, 0.6));
        s.unit(rack::at::FLANGER).knob(3, 0.7).knob(4, 0.4);
        s.reverb(2, 2.6, 0.25);
    });
}
