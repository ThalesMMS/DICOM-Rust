#![forbid(unsafe_code)]
use super::cpr::new_cpr_path_checked;
use super::vec3::Vec3;
pub const CPR_SUGGESTED_PATH_NAMES: [&str; 4] = ["LM", "LAD", "LCx", "RCA"];
pub const CPR_JUNCTION_TOLERANCE_MM: f64 = 1.5;
const JUNCTION_STEP_MM: f64 = 0.5;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum CprBranchState {
    #[default]
    Open,
    Occluded,
    Omitted,
}
impl CprBranchState {
    pub fn code(self) -> &'static str {
        match self {
            CprBranchState::Open => "",
            CprBranchState::Occluded => "occluded",
            CprBranchState::Omitted => "omitted",
        }
    }
    pub fn of_code(code: &str) -> Option<CprBranchState> {
        Some(match code {
            "" => CprBranchState::Open,
            "occluded" => CprBranchState::Occluded,
            "omitted" => CprBranchState::Omitted,
            _ => return None,
        })
    }
}
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CprNamedPath {
    pub id: u64,
    pub name: String,
    pub points: Vec<Vec3>,
    pub assisted: Vec<Vec3>,
    pub parent: Option<u64>,
    pub state: CprBranchState,
}
impl CprNamedPath {
    pub fn route(&self) -> &[Vec3] {
        if self.assisted.len() >= 2 {
            &self.assisted
        } else {
            &self.points
        }
    }
    pub fn traced(&self) -> bool {
        self.points.len() >= 2
    }
    pub fn pending(&self) -> bool {
        !self.traced() || self.state != CprBranchState::Open
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CprJunction {
    pub parent: usize,
    pub parent_arc_mm: f64,
    pub shared_mm: f64,
    pub ostium: Vec3,
    pub gap_mm: f64,
}
impl CprJunction {
    pub fn attached(&self, tolerance_mm: f64) -> bool {
        self.gap_mm <= tolerance_mm
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CprParentError {
    Missing,
    Cycle,
}
impl std::fmt::Display for CprParentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            CprParentError::Missing => "render: no such CPR path",
            CprParentError::Cycle => "render: a CPR path cannot branch from its own branch",
        })
    }
}
impl std::error::Error for CprParentError {}
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CprPathSet {
    entries: Vec<CprNamedPath>,
    selected: usize,
    last_id: u64,
}
fn sampled(route: &[Vec3]) -> Vec<(f64, Vec3)> {
    if let Ok(path) = new_cpr_path_checked(route) {
        let length = path.length();
        let count = (length / JUNCTION_STEP_MM).ceil().max(1.0) as usize;
        return (0..=count)
            .map(|i| {
                let arc = (i as f64 * JUNCTION_STEP_MM).min(length);
                (arc, path.point_at(arc))
            })
            .collect();
    }
    let mut arc = 0.0;
    let mut out = Vec::with_capacity(route.len());
    for (i, p) in route.iter().enumerate() {
        if i > 0 {
            arc += p.sub(route[i - 1]).length();
        }
        out.push((arc, *p));
    }
    out
}
fn nearest_on(line: &[(f64, Vec3)], p: Vec3) -> Option<(f64, f64)> {
    if line.len() == 1 {
        return Some((p.sub(line[0].1).length(), line[0].0));
    }
    line.windows(2)
        .map(|w| {
            let d = w[1].1.sub(w[0].1);
            let squared = d.dot(d);
            let t = if squared > 0.0 {
                (p.sub(w[0].1).dot(d) / squared).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (
                p.sub(w[0].1.add(d.scale(t))).length(),
                w[0].0 + t * (w[1].0 - w[0].0),
            )
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
}
impl CprPathSet {
    pub fn new() -> CprPathSet {
        CprPathSet::default()
    }
    pub fn from_entries(entries: Vec<CprNamedPath>, selected: usize, fallback: &str) -> CprPathSet {
        let mut set = CprPathSet::default();
        for mut entry in entries {
            if entry.id == 0 || set.entries.iter().any(|e| e.id == entry.id) {
                entry.id = 0;
            }
            set.last_id = set.last_id.max(entry.id);
            entry.name = set.unique_name(&entry.name, fallback, None);
            set.entries.push(entry);
        }
        for i in 0..set.entries.len() {
            if set.entries[i].id == 0 {
                set.last_id += 1;
                set.entries[i].id = set.last_id;
            }
        }
        for i in 0..set.entries.len() {
            let ok = set.entries[i]
                .parent
                .and_then(|id| set.index_of(id))
                .is_some_and(|parent| !set.descends(parent, i));
            if !ok {
                set.entries[i].parent = None;
            }
        }
        set.selected = if selected < set.entries.len() {
            selected
        } else {
            0
        };
        set
    }
    pub fn entries(&self) -> &[CprNamedPath] {
        &self.entries
    }
    pub fn selected(&self) -> usize {
        self.selected
    }
    pub fn current(&self) -> Option<&CprNamedPath> {
        self.entries.get(self.selected)
    }
    pub fn names(&self) -> Vec<&str> {
        self.entries.iter().map(|e| e.name.as_str()).collect()
    }
    pub fn index_of(&self, id: u64) -> Option<usize> {
        self.entries.iter().position(|e| e.id == id)
    }
    pub fn unique_name(&self, wanted: &str, fallback: &str, except: Option<usize>) -> String {
        let trimmed = wanted.trim();
        let base = if trimmed.is_empty() {
            fallback
        } else {
            trimmed
        };
        let taken = |name: &str| {
            self.entries
                .iter()
                .enumerate()
                .any(|(i, e)| Some(i) != except && e.name == name)
        };
        if !taken(base) {
            return base.to_string();
        }
        let mut number = 2;
        while taken(&format!("{base} {number}")) {
            number += 1;
        }
        format!("{base} {number}")
    }
    pub fn next_name(&self, generic: &str) -> String {
        CPR_SUGGESTED_PATH_NAMES
            .iter()
            .find(|name| !self.entries.iter().any(|e| e.name == **name))
            .map(|name| name.to_string())
            .unwrap_or_else(|| {
                self.unique_name(
                    &format!("{generic} {}", self.entries.len() + 1),
                    generic,
                    None,
                )
            })
    }
    pub fn store(&mut self, points: &[Vec3], assisted: &[Vec3], default_name: &str) -> bool {
        if self.entries.is_empty() {
            if points.is_empty() {
                return false;
            }
            self.last_id += 1;
            self.entries.push(CprNamedPath {
                id: self.last_id,
                name: default_name.to_string(),
                points: points.to_vec(),
                assisted: assisted.to_vec(),
                ..Default::default()
            });
            self.selected = 0;
            return true;
        }
        let entry = &mut self.entries[self.selected];
        if entry.points == points && entry.assisted == assisted {
            return false;
        }
        entry.points = points.to_vec();
        entry.assisted = assisted.to_vec();
        true
    }
    pub fn add(
        &mut self,
        name: &str,
        points: Vec<Vec3>,
        assisted: Vec<Vec3>,
        fallback: &str,
    ) -> String {
        let unique = self.unique_name(name, fallback, None);
        self.last_id += 1;
        self.entries.push(CprNamedPath {
            id: self.last_id,
            name: unique.clone(),
            points,
            assisted,
            ..Default::default()
        });
        self.selected = self.entries.len() - 1;
        unique
    }
    pub fn select(&mut self, index: usize) {
        if index < self.entries.len() {
            self.selected = index;
        }
    }
    pub fn rename(&mut self, index: usize, name: &str, fallback: &str) {
        if index < self.entries.len() {
            self.entries[index].name = self.unique_name(name, fallback, Some(index));
        }
    }
    pub fn remove(&mut self, index: usize) {
        if index >= self.entries.len() {
            return;
        }
        let removed = self.entries.remove(index);
        for entry in &mut self.entries {
            if entry.parent == Some(removed.id) {
                entry.parent = removed.parent;
            }
        }
        if index <= self.selected {
            self.selected = self.selected.saturating_sub(1);
        }
    }
    pub fn set_state(&mut self, index: usize, state: CprBranchState) {
        if let Some(entry) = self.entries.get_mut(index) {
            entry.state = state;
        }
    }
    fn descends(&self, index: usize, ancestor: usize) -> bool {
        let mut at = Some(index);
        let mut steps = 0;
        while let Some(i) = at {
            if i == ancestor {
                return true;
            }
            steps += 1;
            if steps > self.entries.len() {
                return true;
            }
            at = self.entries[i].parent.and_then(|id| self.index_of(id));
        }
        false
    }
    pub fn set_parent(
        &mut self,
        index: usize,
        parent: Option<usize>,
    ) -> Result<(), CprParentError> {
        if index >= self.entries.len() {
            return Err(CprParentError::Missing);
        }
        let id = match parent {
            None => None,
            Some(parent) => {
                if parent >= self.entries.len() {
                    return Err(CprParentError::Missing);
                }
                if self.descends(parent, index) {
                    return Err(CprParentError::Cycle);
                }
                Some(self.entries[parent].id)
            }
        };
        self.entries[index].parent = id;
        Ok(())
    }
    pub fn parent_of(&self, index: usize) -> Option<usize> {
        self.entries
            .get(index)?
            .parent
            .and_then(|id| self.index_of(id))
    }
    pub fn pending(&self) -> Vec<usize> {
        (0..self.entries.len())
            .filter(|i| self.entries[*i].pending())
            .collect()
    }
    pub fn junction(&self, index: usize, tolerance_mm: f64) -> Option<CprJunction> {
        let parent = self.parent_of(index)?;
        let (child, trunk) = (&self.entries[index], &self.entries[parent]);
        if !child.traced() || !trunk.traced() {
            return None;
        }
        let line = sampled(trunk.route());
        let own = sampled(child.route());
        let mut last = None;
        for (arc, p) in &own {
            let (distance, on_parent) = nearest_on(&line, *p)?;
            if distance > tolerance_mm {
                break;
            }
            last = Some((*arc, *p, distance, on_parent));
        }
        let (start_arc, start) = *own.first()?;
        Some(match last {
            Some((arc, p, distance, on_parent)) => CprJunction {
                parent,
                parent_arc_mm: on_parent,
                shared_mm: arc,
                ostium: p,
                gap_mm: distance,
            },
            None => {
                let (distance, on_parent) = nearest_on(&line, start)?;
                CprJunction {
                    parent,
                    parent_arc_mm: on_parent,
                    shared_mm: start_arc,
                    ostium: start,
                    gap_mm: distance,
                }
            }
        })
    }
    pub fn length_mm(&self, index: usize) -> f64 {
        self.entries
            .get(index)
            .filter(|e| e.traced())
            .and_then(|e| sampled(e.route()).last().map(|(arc, _)| *arc))
            .unwrap_or(0.0)
    }
    pub fn own_range(&self, index: usize, tolerance_mm: f64) -> Option<(f64, f64)> {
        let entry = self.entries.get(index)?;
        if !entry.traced() {
            return None;
        }
        let length = self.length_mm(index);
        let shared = self
            .junction(index, tolerance_mm)
            .map_or(0.0, |j| j.shared_mm.min(length));
        Some((shared, length))
    }
    pub fn owner_of(&self, index: usize, arc_mm: f64, tolerance_mm: f64) -> (usize, f64) {
        let (mut index, mut arc) = (index, arc_mm);
        for _ in 0..self.entries.len() {
            let Some(junction) = self.junction(index, tolerance_mm) else {
                break;
            };
            if arc >= junction.shared_mm || !junction.attached(tolerance_mm) {
                break;
            }
            let route = sampled(self.entries[index].route());
            let at = route
                .iter()
                .min_by(|a, b| (a.0 - arc).abs().total_cmp(&(b.0 - arc).abs()))
                .map(|(_, p)| *p);
            let line = sampled(self.entries[junction.parent].route());
            let Some((_, on_parent)) = at.and_then(|p| nearest_on(&line, p)) else {
                break;
            };
            index = junction.parent;
            arc = on_parent;
        }
        (index, arc)
    }
    pub fn tree_length_mm(&self, tolerance_mm: f64) -> f64 {
        (0..self.entries.len())
            .filter_map(|i| self.own_range(i, tolerance_mm))
            .map(|(from, to)| to - from)
            .sum()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn line(from: Vec3, to: Vec3, n: usize) -> Vec<Vec3> {
        (0..=n)
            .map(|i| from.add(to.sub(from).scale(i as f64 / n as f64)))
            .collect()
    }
    fn p(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }
    fn some(text: f64) -> Vec<Vec3> {
        vec![p(text, 0.0, 0.0), p(text, 0.0, 10.0)]
    }
    #[test]
    fn several_paths_keep_their_names_and_the_one_shown() {
        let mut set = CprPathSet::new();
        assert!(set.current().is_none());
        assert_eq!(set.next_name("Path"), "LM");
        assert!(!set.store(&[], &[], "Path"), "nothing to keep");
        assert!(set.store(&some(1.0), &[], "Path"));
        assert_eq!((set.names(), set.selected()), (vec!["Path"], 0));
        let name = set.next_name("Path");
        assert_eq!(set.add(&name, some(2.0), Vec::new(), "Path"), "LM");
        assert_eq!(set.add("LAD", some(3.0), Vec::new(), "Path"), "LAD");
        assert_eq!(set.add("LAD", some(4.0), Vec::new(), "Path"), "LAD 2");
        assert_eq!(set.add("   ", some(5.0), Vec::new(), "Path"), "Path 2");
        assert_eq!((set.selected(), set.next_name("Path").as_str()), (4, "LCx"));
        set.select(2);
        assert!(set.store(&some(3.5), &[], "Path"));
        assert!(!set.store(&some(3.5), &[], "Path"), "unchanged");
        set.rename(1, "LAD", "Path");
        assert_eq!(set.names(), ["Path", "LAD 3", "LAD", "LAD 2", "Path 2"]);
        set.rename(1, "Left main", "Path");
        set.rename(2, "LAD", "Path");
        assert_eq!((set.names()[1], set.names()[2]), ("Left main", "LAD"));
        let ids: Vec<u64> = set.entries().iter().map(|e| e.id).collect();
        assert_eq!(ids, [1, 2, 3, 4, 5]);
        assert_eq!(set.current().map(|e| e.points.clone()), Some(some(3.5)));
        let read = CprPathSet::from_entries(set.entries().to_vec(), set.selected(), "Path");
        assert_eq!(read, set);
        let mut fewer = read;
        fewer.remove(2);
        assert_eq!(fewer.names(), ["Path", "Left main", "LAD 2", "Path 2"]);
        assert_eq!(fewer.current().map(|e| e.name.as_str()), Some("Left main"));
        fewer.remove(0);
        assert_eq!(fewer.current().map(|e| e.name.as_str()), Some("Left main"));
        assert_eq!(fewer.selected(), 0);
        fewer.remove(7);
        assert_eq!(fewer.entries().len(), 3);
        assert_eq!(fewer.add("New", some(9.0), Vec::new(), "Path"), "New");
        assert_eq!(fewer.current().map(|e| e.id), Some(6));
        for _ in 0..4 {
            fewer.remove(0);
        }
        assert!(fewer.entries().is_empty() && fewer.selected() == 0);
        assert!(fewer.current().is_none());
    }
    fn tree() -> CprPathSet {
        let mut set = CprPathSet::new();
        set.add(
            "Trunk",
            line(p(0.0, 0.0, 0.0), p(0.0, 0.0, 40.0), 8),
            Vec::new(),
            "Path",
        );
        let mut left = line(p(0.0, 0.0, 0.0), p(0.0, 0.0, 20.0), 4);
        left.extend(line(p(4.0, 0.0, 24.0), p(24.0, 0.0, 44.0), 5));
        set.add("Left", left, Vec::new(), "Path");
        let mut right = line(p(0.0, 0.0, 0.0), p(0.0, 0.0, 20.0), 4);
        right.extend(line(p(-4.0, 0.0, 24.0), p(-24.0, 0.0, 44.0), 5));
        set.add("Right", right, Vec::new(), "Path");
        set.add(
            "Side",
            line(p(0.0, 0.0, 30.0), p(0.0, 15.0, 30.0), 5),
            Vec::new(),
            "Path",
        );
        set.add(
            "Apart",
            line(p(0.0, 8.0, 10.0), p(0.0, 20.0, 10.0), 4),
            Vec::new(),
            "Path",
        );
        for branch in 1..5 {
            set.set_parent(branch, Some(0))
                .unwrap_or_else(|e| panic!("{e}"));
        }
        set
    }
    #[test]
    fn a_shared_trunk_is_counted_once() {
        let set = tree();
        let tolerance = CPR_JUNCTION_TOLERANCE_MM;
        assert!(
            set.junction(0, tolerance).is_none(),
            "the trunk has no parent"
        );
        for branch in [1, 2] {
            let junction = set
                .junction(branch, tolerance)
                .unwrap_or_else(|| panic!("junction"));
            assert_eq!(junction.parent, 0);
            assert!(
                (20.0..24.5).contains(&junction.shared_mm),
                "{}",
                junction.shared_mm
            );
            assert!((junction.parent_arc_mm - junction.shared_mm).abs() < 1.0);
            assert!(junction.attached(tolerance));
            let (from, to) = set
                .own_range(branch, tolerance)
                .unwrap_or_else(|| panic!("own"));
            assert_eq!(from, junction.shared_mm);
            assert!((to - set.length_mm(branch)).abs() < 1e-9 && to > from + 25.0);
            let (owner, arc) = set.owner_of(branch, 10.0, tolerance);
            assert_eq!(owner, 0);
            assert!((arc - 10.0).abs() < 0.5, "{arc}");
            assert_eq!(set.owner_of(branch, 35.0, tolerance), (branch, 35.0));
        }
        let side = set
            .junction(3, tolerance)
            .unwrap_or_else(|| panic!("junction"));
        assert!(side.shared_mm <= tolerance + 0.5 && (side.parent_arc_mm - 30.0).abs() < 0.5);
        let apart = set
            .junction(4, tolerance)
            .unwrap_or_else(|| panic!("junction"));
        assert_eq!(apart.shared_mm, 0.0);
        assert!((apart.gap_mm - 8.0).abs() < 1e-6 && !apart.attached(tolerance));
        assert!((apart.parent_arc_mm - 10.0).abs() < 0.5);
        let (from, to) = set.own_range(4, tolerance).unwrap_or_else(|| panic!("own"));
        assert!(from == 0.0 && (to - 12.0).abs() < 1e-6, "{from} {to}");
        let every: f64 = (0..5).map(|i| set.length_mm(i)).sum();
        let shared: f64 = (1..5)
            .filter_map(|i| set.junction(i, tolerance))
            .map(|j| j.shared_mm)
            .sum();
        let tree = set.tree_length_mm(tolerance);
        assert!((tree - (every - shared)).abs() < 1e-9);
        assert!(shared > 40.0 && tree < every - 40.0, "{tree} of {every}");
    }
    #[test]
    fn parents_states_and_pending_branches() {
        let mut set = tree();
        assert_eq!(set.set_parent(0, Some(1)), Err(CprParentError::Cycle));
        assert_eq!(set.set_parent(1, Some(1)), Err(CprParentError::Cycle));
        assert_eq!(set.set_parent(1, Some(9)), Err(CprParentError::Missing));
        set.set_parent(3, Some(1)).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(set.set_parent(1, Some(3)), Err(CprParentError::Cycle));
        assert_eq!(set.parent_of(3), Some(1));
        set.add("Pending", Vec::new(), Vec::new(), "Path");
        set.set_state(2, CprBranchState::Occluded);
        set.set_state(4, CprBranchState::Omitted);
        assert_eq!(set.pending(), [2, 4, 5]);
        set.set_state(4, CprBranchState::Open);
        assert_eq!(set.pending(), [2, 5]);
        set.remove(1);
        assert_eq!(set.names(), ["Trunk", "Right", "Side", "Apart", "Pending"]);
        assert_eq!(set.parent_of(2), Some(0));
        let mut entries = set.entries().to_vec();
        entries[0].parent = Some(entries[1].id);
        entries[3].parent = Some(77);
        entries[4].id = entries[0].id;
        let read = CprPathSet::from_entries(entries, 9, "Path");
        assert_eq!(read.selected(), 0);
        assert_eq!(read.parent_of(3), None);
        assert!(read.parent_of(0).is_none() || read.parent_of(1).is_none());
        let mut ids: Vec<u64> = read.entries().iter().map(|e| e.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 5);
        for state in [
            CprBranchState::Open,
            CprBranchState::Occluded,
            CprBranchState::Omitted,
        ] {
            assert_eq!(CprBranchState::of_code(state.code()), Some(state));
        }
        assert_eq!(CprBranchState::of_code("other"), None);
    }
}
