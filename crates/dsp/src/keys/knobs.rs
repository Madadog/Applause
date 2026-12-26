//! **What a keyboard's parameters are written down as**, and where they stand.
//!
//! A sound is nothing but where these stand, so any of them can be moved to
//! make one that is in no list.

use applause_plugin::ParamInfo;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Travel {
    Line,
    /// Hertz, seconds and times something.
    Log,
    /// One of these.
    Pick(&'static [&'static str]),
    /// A key of the keyboard, or 0 for none.
    Whole,
}

/// One parameter.
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub id: u32,
    pub name: &'static str,
    pub section: &'static str,
    pub min: f32,
    pub max: f32,
    pub rest: f32,
    pub travel: Travel,
}

impl Spec {
    fn fit(&self, value: f32) -> f32 {
        let v = value.clamp(self.min, self.max);
        match self.travel {
            Travel::Whole | Travel::Pick(_) => v.round(),
            _ => v,
        }
    }

    fn info(&self, value: f32) -> ParamInfo {
        let info = match self.travel {
            Travel::Pick(names) => ParamInfo::choice(self.id, self.name, names, value),
            _ => ParamInfo::new(self.id, self.name, self.min, self.max, value),
        };
        let info = match self.travel {
            Travel::Log => info.log(),
            Travel::Whole => info.step(),
            _ => info,
        };
        info.with_default(self.rest).in_section(self.section)
    }
}

/// All of an instrument's, as they are written down.
#[derive(Debug, Default)]
pub struct Table {
    pub specs: Vec<Spec>,
    by: Vec<Option<usize>>,
    section: &'static str,
}

impl Table {
    /// What follows is under this heading.
    pub fn section(&mut self, name: &'static str) {
        self.section = name;
    }

    fn put(&mut self, id: u32, name: &'static str, span: [f32; 3], travel: Travel) {
        let [min, max, rest] = span;
        if self.by.len() <= id as usize {
            self.by.resize(id as usize + 1, None);
        }
        debug_assert!(self.by[id as usize].is_none(), "{id} twice");
        self.by[id as usize] = Some(self.specs.len());
        self.specs.push(Spec {
            id,
            name,
            section: self.section,
            min,
            max,
            rest,
            travel,
        });
    }

    /// From, to, and where it rests.
    pub fn line(&mut self, id: u32, name: &'static str, span: [f32; 3]) {
        self.put(id, name, span, Travel::Line);
    }

    pub fn log(&mut self, id: u32, name: &'static str, span: [f32; 3]) {
        self.put(id, name, span, Travel::Log);
    }

    pub fn whole(&mut self, id: u32, name: &'static str, span: [f32; 3]) {
        self.put(id, name, span, Travel::Whole);
    }

    pub fn pick(&mut self, id: u32, name: &'static str, names: &'static [&'static str], rest: f32) {
        let span = [0.0, names.len() as f32 - 1.0, rest];
        self.put(id, name, span, Travel::Pick(names));
    }

    pub fn spec(&self, id: u32) -> Option<&Spec> {
        let at = self.by.get(id as usize).copied().flatten()?;
        Some(&self.specs[at])
    }
}

/// Every parameter's value, by its number.
#[derive(Clone, Debug)]
pub struct Values {
    table: &'static Table,
    at: Box<[f32]>,
}

impl PartialEq for Values {
    fn eq(&self, other: &Self) -> bool {
        self.at == other.at
    }
}

impl Values {
    pub fn new(table: &'static Table) -> Self {
        let mut at = vec![0.0; table.by.len()].into_boxed_slice();
        for s in &table.specs {
            at[s.id as usize] = s.rest;
        }
        Values { table, at }
    }

    #[inline]
    pub fn get(&self, id: u32) -> f32 {
        self.at.get(id as usize).copied().unwrap_or(0.0)
    }

    /// One held out of a hundred, out of one.
    #[inline]
    pub fn part(&self, id: u32) -> f32 {
        0.01 * self.get(id)
    }

    pub fn pick(&self, id: u32) -> usize {
        self.get(id).max(0.0) as usize
    }

    pub fn on(&self, id: u32) -> bool {
        self.get(id) >= 0.5
    }

    /// Whether there is such a parameter and that was news to it. Allocates
    /// nothing.
    pub fn set(&mut self, id: u32, value: f32) -> bool {
        let Some(spec) = self.table.spec(id) else {
            return false;
        };
        if !value.is_finite() {
            return false;
        }
        let value = spec.fit(value);
        std::mem::replace(&mut self.at[id as usize], value) != value
    }

    pub fn infos(&self) -> Vec<ParamInfo> {
        let all = self.table.specs.iter();
        all.map(|s| s.info(self.get(s.id))).collect()
    }
}

/// What a test of any table of them asks.
#[cfg(test)]
pub fn hold_together(table: &'static Table) {
    let mut names = std::collections::HashSet::new();
    for s in &table.specs {
        assert!(s.min < s.max && s.rest >= s.min && s.rest <= s.max, "{s:?}");
        assert!(names.insert(s.name), "two called {}", s.name);
        assert!(s.travel != Travel::Log || s.min > 0.0, "{}", s.name);
    }
    let mut v = Values::new(table);
    for info in v.infos() {
        assert_eq!(info.value, info.default, "{}", info.name);
        assert!(!v.set(info.id, f32::NAN) && !v.set(info.id, f32::INFINITY));
        v.set(info.id, -1e9);
        assert_eq!(v.get(info.id), info.min, "{}", info.name);
        v.set(info.id, 1e9);
        assert_eq!(v.get(info.id), info.max, "{}", info.name);
    }
    assert!(!v.set(9_999, 1.0));
}
