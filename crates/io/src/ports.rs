//! **What the server calls its capture ports**, so that a socket has a name
//! before anybody has typed one.
//!
//! cpal opens ports and joins them to the hardware's in order, and says
//! nothing of what the hardware's are called. JACK — which is also what
//! PipeWire answers to — knows: `system:capture_1` on a plain JACK server,
//! which says nothing a number does not, but `Scarlett 2i2:capture_FL`, or
//! `Mixer:Mic 2`, where the driver has something to say.
//!
//! Asking is a client of its own, opened and closed again, that makes no
//! port: nothing is recorded and nothing is heard. ALSA has no such names,
//! and gives none.

use crate::cpal;

/// What a list of the server's physical capture ports amounts to, a name a
/// channel, in order: empty where the port's name says no more than which
/// one it is.
///
/// `client:port`, as JACK writes them. Where the ports belong to several
/// devices each name says whose it is.
pub fn socket_names(ports: &[String]) -> Vec<String> {
    let split = |p: &str| -> (String, String) {
        match p.split_once(':') {
            Some((client, port)) => (client.trim().to_string(), port.trim().to_string()),
            None => (String::new(), p.trim().to_string()),
        }
    };
    let parts: Vec<(String, String)> = ports.iter().map(|p| split(p)).collect();
    let several = parts.windows(2).any(|w| w[0].0 != w[1].0);
    let mut out: Vec<String> = parts
        .iter()
        .map(|(client, port)| {
            let said = port_says(port);
            match (several, said.is_empty(), client.as_str()) {
                // Nothing but a number, on one device of several: the device
                // is worth saying.
                (true, true, "system" | "") => String::new(),
                (true, true, client) => client.to_string(),
                (true, false, "system" | "") => said,
                (true, false, client) => format!("{client} {said}"),
                (false, _, _) => said,
            }
        })
        .map(|name| name.chars().take(24).collect())
        .collect();
    while out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    out
}

/// What a port's own name says beyond its number.
fn port_says(port: &str) -> String {
    let lower = port.to_ascii_lowercase();
    let rest = ["capture_", "capture ", "input_", "input ", "in_", "in "]
        .iter()
        .find_map(|prefix| lower.strip_prefix(prefix).map(|_| &port[prefix.len()..]))
        .unwrap_or(port)
        .trim();
    // A number, or the nth of nothing in particular.
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let upper = rest.to_ascii_uppercase();
    if rest.is_empty() || digits(rest) || upper.strip_prefix("AUX").is_some_and(digits) {
        return String::new();
    }
    // Where it stands in a layout, as PipeWire abbreviates it.
    let place = match upper.as_str() {
        "FL" => "Left",
        "FR" => "Right",
        "FC" => "Centre",
        "LFE" => "LFE",
        "RL" => "Rear left",
        "RR" => "Rear right",
        "SL" => "Side left",
        "SR" => "Side right",
        "MONO" => "Mono",
        _ => "",
    };
    match place {
        "" => rest.replace('_', " "),
        place => place.to_string(),
    }
}

/// The server's physical capture ports as it names them, in the order cpal
/// joins its own to them. Empty on a host that is not JACK, and when the
/// server does not answer.
pub fn capture_ports(host: &cpal::Host) -> Vec<String> {
    #[cfg(target_os = "linux")]
    {
        if host.id() != cpal::HostId::Jack {
            return Vec::new();
        }
        let options = jack::ClientOptions::NO_START_SERVER;
        let Ok((client, _)) = jack::Client::new("applause-names", options) else {
            return Vec::new();
        };
        // What the hardware puts out is what a program takes in.
        let flags = jack::PortFlags::IS_PHYSICAL | jack::PortFlags::IS_OUTPUT;
        client.ports(None, Some("32 bit float mono audio"), flags)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = host;
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(ports: &[&str]) -> Vec<String> {
        socket_names(&ports.iter().map(|p| p.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn a_port_called_by_its_number_alone_has_no_name() {
        assert!(names(&["system:capture_1", "system:capture_2"]).is_empty());
        assert!(names(&["UMC1820:capture_AUX0", "UMC1820:capture_AUX7"]).is_empty());
    }

    #[test]
    fn a_port_that_says_something_is_called_that() {
        assert_eq!(names(&["Scarlett 2i2:capture_FL", "Scarlett 2i2:capture_FR"]), ["Left", "Right"]);
        assert_eq!(
            names(&["Desk:Mic_1", "Desk:capture_3", "Desk:capture_Guitar DI"]),
            ["Mic 1", "", "Guitar DI"]
        );
        assert_eq!(names(&["Webcam:capture_MONO"]), ["Mono"]);
    }

    #[test]
    fn with_several_devices_each_says_whose_it_is() {
        assert_eq!(
            names(&[
                "Scarlett 2i2:capture_FL",
                "Scarlett 2i2:capture_FR",
                "Webcam:capture_MONO",
                "UMC:capture_AUX0",
                "system:capture_1",
            ]),
            ["Scarlett 2i2 Left", "Scarlett 2i2 Right", "Webcam Mono", "UMC"]
        );
    }

    #[test]
    fn a_name_is_no_longer_than_a_typed_one_may_be() {
        let long = format!("Card:capture_{}", "x".repeat(60));
        assert_eq!(names(&[&long])[0].chars().count(), 24);
    }
}
