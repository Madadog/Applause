//! **Numbers as words**: counting, ordinals, years, decimals.

const ONES: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 10] = [
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];
const BIG: [&str; 6] = [
    "",
    "thousand",
    "million",
    "billion",
    "trillion",
    "quadrillion",
];

fn under_thousand(n: u64, out: &mut Vec<&'static str>) {
    if n >= 100 {
        out.extend([ONES[(n / 100) as usize], "hundred"]);
        if !n.is_multiple_of(100) {
            out.push("and");
        }
    }
    let n = (n % 100) as usize;
    if n >= 20 {
        out.push(TENS[n / 10]);
        if !n.is_multiple_of(10) {
            out.push(ONES[n % 10]);
        }
    } else if n > 0 {
        out.push(ONES[n]);
    }
}

/// `1984` as one thousand nine hundred and eighty four.
pub fn cardinal(n: u64) -> Vec<&'static str> {
    if n == 0 {
        return vec!["zero"];
    }
    let mut out = Vec::new();
    for (k, name) in BIG.iter().enumerate().rev() {
        let part = n / 1000u64.pow(k as u32) % 1000;
        if part == 0 {
            continue;
        }
        // "one thousand and five", as "one hundred and five".
        if k == 0 && part < 100 && !out.is_empty() {
            out.push("and");
        }
        under_thousand(part, &mut out);
        if k > 0 {
            out.push(name);
        }
    }
    out
}

/// The word a cardinal's last word becomes: `three`, `third`.
fn th(word: &str) -> String {
    match word {
        "one" => "first".into(),
        "two" => "second".into(),
        "three" => "third".into(),
        "five" => "fifth".into(),
        "eight" => "eighth".into(),
        "nine" => "ninth".into(),
        "twelve" => "twelfth".into(),
        w => match w.strip_suffix('y') {
            Some(stem) => format!("{stem}ieth"),
            None => format!("{w}th"),
        },
    }
}

pub fn ordinal(n: u64) -> Vec<String> {
    let mut out: Vec<String> = cardinal(n).into_iter().map(String::from).collect();
    if let Some(last) = out.last_mut() {
        *last = th(last);
    }
    out
}

/// `1984` as nineteen eighty four.
pub fn year(n: u64) -> Vec<&'static str> {
    let (century, rest) = (n / 100, n % 100);
    if !(1100..2100).contains(&n) || (2000..2010).contains(&n) {
        return cardinal(n);
    }
    let mut out = cardinal(century);
    match rest {
        0 => out.push("hundred"),
        1..=9 => out.extend(["oh", ONES[rest as usize]]),
        _ => under_thousand(rest, &mut out),
    }
    out
}

/// One digit after another.
pub fn digits(s: &str) -> Vec<&'static str> {
    s.bytes()
        .filter(u8::is_ascii_digit)
        .map(|d| ONES[usize::from(d - b'0')])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_read_as_people_read_them() {
        let said = |v: Vec<&str>| v.join(" ");
        assert_eq!(said(cardinal(0)), "zero");
        assert_eq!(said(cardinal(21)), "twenty one");
        assert_eq!(said(cardinal(105)), "one hundred and five");
        assert_eq!(said(cardinal(1_005)), "one thousand and five");
        assert_eq!(
            said(cardinal(2_340_017)),
            "two million three hundred and forty thousand and seventeen"
        );
        assert_eq!(said(year(1961)), "nineteen sixty one");
        assert_eq!(said(year(1905)), "nineteen oh five");
        assert_eq!(said(year(2007)), "two thousand and seven");
        assert_eq!(said(year(2026)), "twenty twenty six");
        assert_eq!(said(year(1900)), "nineteen hundred");
        assert_eq!(ordinal(21).join(" "), "twenty first");
        assert_eq!(ordinal(12).join(" "), "twelfth");
        assert_eq!(ordinal(30).join(" "), "thirtieth");
        assert_eq!(said(digits("407")), "four zero seven");
        // The largest there is does not trip it.
        assert!(!cardinal(u64::MAX).is_empty());
    }
}
