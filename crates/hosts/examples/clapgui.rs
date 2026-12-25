//! Which CLAP plugins on this machine can open a window, and how.
//!
//!   cargo run -p applause-hosts --example clapgui --features clap
//!   cargo run -p applause-hosts --example clapgui --features clap -- Cardinal
//!
//! Prints one line per plugin: whether it implements `clap.gui` at all, and
//! what [`negotiate_gui`](applause_hosts::clap_host) would choose for it —
//! `floating` (the plugin owns its window; the host needs nothing) or
//! `embedded` (the host must supply a parent window).
//!
//! This is a *hosting* probe, not a windowing one: it instantiates each plugin
//! and asks, without opening anything. The answer decides which plugins a
//! floating-only host can show, so it is worth being able to re-ask on a
//! machine whose plugin folder is not this one.

use applause_hosts::{clap_host, PluginKey};

fn main() {
    let filter = std::env::args().nth(1);
    let found = clap_host::scan_clap();
    let mut floating = 0;
    let mut embedded = 0;
    let mut none = 0;

    println!("== {} CLAP plugins ==", found.len());
    for desc in &found {
        if let Some(f) = &filter {
            if !desc.name.to_lowercase().contains(&f.to_lowercase()) {
                continue;
            }
        }
        let PluginKey::Clap { .. } = &desc.key else {
            continue;
        };
        // 48k/512 is a throwaway configuration: nothing is processed here.
        let plan = match applause_hosts::instantiate_desc(desc, 48_000.0, 512) {
            Ok(mut got) => match got.handle.as_mut().and_then(|h| h.as_clap_mut()) {
                Some(h) => {
                    if h.has_gui() {
                        h.plan_gui()
                            .map(|p| if p.floating { "floating" } else { "embedded" })
                    } else {
                        Err("no clap.gui".to_string())
                    }
                }
                None => Err("no handle".to_string()),
            },
            Err(e) => Err(format!("instantiate: {e}")),
        };
        match plan {
            Ok("floating") => floating += 1,
            Ok(_) => embedded += 1,
            Err(_) => none += 1,
        }
        match plan {
            Ok(how) => println!("{:40} {how}", desc.name),
            Err(why) => println!("{:40} — {why}", desc.name),
        }
    }
    println!("\nfloating {floating} · embedded {embedded} · no GUI {none}");
}
