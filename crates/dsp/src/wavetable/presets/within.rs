//! With a graph: effects that every note has to itself.

use super::super::board::{dest, source};
use super::super::filters::Kind;
use super::super::graph::{fx, Kind as Fx, AMP, FILTER_1, OSC, OUT};
use super::words::*;
use super::Add;

pub fn write(add: Add<'_>) {
    // The growl is folded, as far as an LFO in the song's time has it, and the sub under
    // it is not.
    add(0, "Clean Under", -1.3, |s| {
        s.osc(1).table("Round to growl", 0.45).phase(0.0);
        s.sub(0, -1, 0.8).sub_past();
        s.filter(1, Kind::Ladder, 700.0, 0.3).track(1, 0.4);
        s.env(1, adsr(0.002, 0.5, 0.85, 0.09));
        s.graph(|g| {
            let all = g.ways();
            let on = all.iter().find(|f| f.from == FILTER_1).expect("a way");
            g.insert(*on, Fx::Fold);
        });
        s.fx(1, [0.3, 0.1, 0.8, 1.0]);
        s.synced(1, SINE, "1/8").slot(lfo_of(1), dest::FX, 0.25);
        s.slot(source::WHEEL, dest::FX, 0.3).legato(0.03);
    });
    // Saws, each key through an amplifier of its own.
    add(3, "Loud Chords", -8.8, |s| {
        s.osc(1).analog(0.667, 0.5, 0.0).copies(3, 9.0, 0.6);
        s.osc(2).analog(0.667, 0.5, 0.0).semis(12).level(0.35);
        s.filter(1, Kind::Low12, 2_600.0, 0.1).track(1, 0.5);
        s.env(1, adsr(0.002, 1.4, 0.55, 0.15));
        s.env(2, adsr(0.001, 0.4, 0.0, 0.2)).opens(2, 1, 1.2);
        s.graph(|g| {
            g.insert_before(AMP, Fx::Drive);
        }).fx(1, [0.6, 0.25, 0.7, 1.0]);
        s.slot(source::VELOCITY, dest::FX, 0.25);
        s.slot(source::WHEEL, dest::FX, 0.3);
    });
    // A breath, and a string for every key that it sets going.
    add(4, "Breath on Wire", -5.5, |s| {
        s.osc(1).noise(0, 0.6, 0.3, 0.5);
        s.env(1, adsr(0.002, 0.07, 0.0, 0.05));
        s.graph(|g| {
            g.insert_before(OUT, Fx::Comb);
            g.insert_before(fx(0), Fx::Drive);
        });
        s.fx(1, [0.5, 0.84, 0.8, 1.0]).fx(2, [0.65, 0.0, 0.7, 1.0]);
        s.slot(source::VELOCITY, dest::FX + 1, 0.25);
        s.reverb(1, 1.2, 0.15);
    });
    // Notches over every key, all walking together, and a clean second under them.
    add(8, "Walking Notches", 3.6, |s| {
        s.osc(1).table("Two of them", 0.5).copies(5, 16.0, 0.9);
        s.osc(2).table("Round to growl", 0.0).semis(-12).level(0.5);
        s.filter(1, Kind::Low12, 2_400.0, 0.1).track(1, 0.5);
        s.env(1, adsr(0.6, 1.0, 0.9, 1.4));
        s.graph(|g| {
            g.insert_before(FILTER_1, Fx::Phaser);
            g.send(OSC + 1, AMP);
        });
        s.fx(1, [0.5, 0.65, 0.5, 0.5]);
        s.lfo(1, TRIANGLE, 0.13).slot(lfo_of(1), dest::FX, 0.3);
        s.reverb(2, 2.4, 0.2);
    });
}
