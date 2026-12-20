use super::{
    ContentItem, ImageReference, SrError, content_item_data_set,
    read::{Decoder, read_content_items_bounded},
    seq_element, tags,
};
use crate::object::{DataSet, Object, Value};
use std::collections::HashSet;
#[derive(Clone, PartialEq)]
struct Node {
    item: ContentItem,
    parent: Option<usize>,
    ordinal: usize,
    end: usize,
}
pub struct Encoded(Option<DataSet>);
fn take_children(ds: &mut DataSet) -> Vec<DataSet> {
    let Some(i) = ds
        .elements
        .iter()
        .position(|e| e.tag() == tags::CONTENT_SEQUENCE)
    else {
        return vec![];
    };
    match ds.elements.remove(i).value {
        Value::Sequence(items) => items,
        _ => vec![],
    }
}
impl Drop for Encoded {
    fn drop(&mut self) {
        let mut stack: Vec<_> = self.0.take().into_iter().collect();
        while let Some(mut data) = stack.pop() {
            stack.extend(take_children(&mut data))
        }
    }
}
impl Encoded {
    pub fn from_dataset(ds: DataSet) -> Self {
        Self(Some(ds))
    }
    pub fn dataset(&self) -> &DataSet {
        self.0.as_ref().expect("owned dataset")
    }
}
#[derive(Clone, PartialEq)]
pub struct Tree(Vec<Node>);
impl Tree {
    fn finish(mut nodes: Vec<Node>) -> Self {
        for i in (0..nodes.len()).rev() {
            if let Some(p) = nodes[i].parent {
                nodes[p].end = nodes[p].end.max(nodes[i].end)
            }
        }
        Self(nodes)
    }
    pub fn new(root: ContentItem) -> Self {
        let mut nodes = vec![];
        let mut stack = vec![(root, None, 0)];
        while let Some((mut item, parent, ordinal)) = stack.pop() {
            let index = nodes.len();
            for (i, child) in std::mem::take(&mut item.children)
                .into_iter()
                .enumerate()
                .rev()
            {
                stack.push((child, Some(index), i))
            }
            nodes.push(Node {
                item,
                parent,
                ordinal,
                end: index + 1,
            });
        }
        Self::finish(nodes)
    }
    pub fn subtree(&self, index: usize) -> impl Iterator<Item = &ContentItem> {
        let nodes = self.0.get(index).map_or(&[][..], |n| &self.0[index..n.end]);
        nodes.iter().map(|n| &n.item)
    }
    pub fn path(&self, mut index: usize) -> Option<Vec<usize>> {
        let mut path = vec![];
        while let Some(p) = self.0.get(index)?.parent {
            path.push(self.0[index].ordinal);
            index = p;
        }
        path.reverse();
        Some(path)
    }
    pub fn sources(&self, index: usize) -> Vec<&ImageReference> {
        let mut seen = HashSet::new();
        self.subtree(index)
            .map(|c| &c.image)
            .filter(|r| {
                !r.sop_instance_uid.is_empty()
                    && seen.insert((
                        &r.study_instance_uid,
                        &r.series_instance_uid,
                        &r.sop_class_uid,
                        &r.sop_instance_uid,
                        &r.frames,
                    ))
            })
            .collect()
    }
    pub fn region(&self, index: usize) -> Option<usize> {
        self.subtree(index)
            .position(|c| matches!(c.value_type.as_str(), "SCOORD" | "SCOORD3D"))
            .map(|n| n + index)
    }
    pub fn measurements(&self, index: usize) -> impl Iterator<Item = (usize, &super::Measurement)> {
        self.subtree(index)
            .enumerate()
            .filter_map(move |(i, c)| Some((i + index, c.measurement.as_ref()?)))
    }
    pub fn tracking(&self, mut index: usize) -> Option<(&str, &str)> {
        loop {
            let node = self.0.get(index)?;
            if node.item.value_type == "CONTAINER" {
                let mut id = "";
                let mut uid = "";
                let mut i = index + 1;
                while i < node.end {
                    let c = &self.0[i].item;
                    if c.concept_name.coding_scheme_designator == "DCM" {
                        match c.concept_name.code_value.as_str() {
                            "112039" => id = &c.text,
                            "112040" => uid = &c.uid,
                            _ => {}
                        }
                    }
                    i = self.0[i].end;
                }
                if !id.is_empty() || !uid.is_empty() {
                    return Some((id, uid));
                }
            }
            index = node.parent?;
        }
    }
    pub fn encode(&self) -> Result<Encoded, SrError> {
        let mut items = self
            .0
            .iter()
            .map(|n| content_item_data_set(&n.item).map(Some))
            .collect::<Result<Vec<_>, _>>()?;
        for i in (0..self.0.len()).rev() {
            let mut children = vec![];
            let mut j = i + 1;
            while j < self.0[i].end {
                children.push(items[j].take().expect("unique child"));
                j = self.0[j].end;
            }
            if !children.is_empty() {
                items[i]
                    .as_mut()
                    .expect("parent")
                    .elements
                    .push(seq_element(tags::CONTENT_SEQUENCE, children));
            }
        }
        Ok(Encoded(items.remove(0)))
    }
    pub fn decode(mut wire: Encoded) -> (Option<Self>, Vec<Vec<usize>>) {
        let mut nodes = vec![];
        let mut issues = vec![];
        let mut pending = vec![(
            wire.0.take().expect("owned dataset"),
            None,
            0,
            None::<Vec<usize>>,
        )];
        let mut decoder = Decoder::bounded(1, 100_000, 100_000, 256);
        while let Some((mut ds, parent, ordinal, skipped)) = pending.pop() {
            let children = take_children(&mut ds);
            let value = if skipped.is_some() {
                None
            } else {
                let obj = Object::from_elements(ds.elements);
                read_content_items_bounded(&mut decoder, &[obj])
                    .ok()
                    .and_then(|mut items| items.pop())
                    .filter(|item| {
                        !item.value_type.is_empty()
                            || !item.referenced_content_item_identifier.is_empty()
                    })
            };
            let index = nodes.len();
            let mut omit = skipped;
            if let Some(item) = value {
                let by_ref = !item.referenced_content_item_identifier.is_empty();
                nodes.push(Node {
                    item,
                    parent,
                    ordinal,
                    end: index + 1,
                });
                if by_ref && !children.is_empty() {
                    omit = Self::path_in(&nodes, Some(index))
                }
            } else {
                let path = omit.take().unwrap_or_else(|| {
                    let mut p = Self::path_in(&nodes, parent).unwrap_or_default();
                    if parent.is_some() {
                        p.push(ordinal)
                    }
                    p
                });
                issues.push(path.clone());
                omit = Some(path);
            }
            for (n, child) in children.into_iter().enumerate().rev() {
                let ignored = omit.as_ref().map(|p| {
                    let mut p = p.clone();
                    p.push(n);
                    p
                });
                pending.push((child, Some(index), n, ignored));
            }
        }
        ((!nodes.is_empty()).then(|| Self::finish(nodes)), issues)
    }
    fn path_in(nodes: &[Node], index: Option<usize>) -> Option<Vec<usize>> {
        let mut i = index?;
        let mut path = vec![];
        while let Some(parent) = nodes.get(i)?.parent {
            path.push(nodes[i].ordinal);
            i = parent;
        }
        path.reverse();
        Some(path)
    }
}
#[derive(Debug, PartialEq, Eq)]
pub struct Problem {
    pub index: usize,
    pub code: &'static str,
}
pub fn spatial_points(kind: &str, v: &[f64]) -> bool {
    if !v.len().is_multiple_of(3) || v.iter().any(|x| !x.is_finite()) {
        return false;
    }
    match kind {
        "POINT" => v.len() == 3,
        "MULTIPOINT" => v.len() >= 3,
        "POLYLINE" => v.len() >= 6,
        "POLYGON" => v.len() >= 9 && v[..3] == v[v.len() - 3..],
        "ELLIPSE" => v.len() == 12,
        "ELLIPSOID" => v.len() == 18,
        _ => false,
    }
}
pub fn supported_template(sop: &str, template: &str) -> bool {
    match sop {
        "1.2.840.10008.5.1.4.1.1.88.11" => template == "2000",
        "1.2.840.10008.5.1.4.1.1.88.22"
        | "1.2.840.10008.5.1.4.1.1.88.33"
        | "1.2.840.10008.5.1.4.1.1.88.34" => matches!(template, "1500" | "2000"),
        "1.2.840.10008.5.1.4.1.1.88.59" => matches!(template, "" | "2010"),
        _ => false,
    }
}
impl Tree {
    pub fn problems(&self, sop: &str, template: &str) -> Vec<Problem> {
        let mut issues = vec![];
        if !supported_template(sop, template) {
            issues.push(Problem {
                index: 0,
                code: "template",
            })
        }
        let mut evidence = false;
        let references = self.reference_issues(sop);
        for (index, item) in self.subtree(0).enumerate() {
            let mut fail = |code| issues.push(Problem { index, code });
            if index != 0
                && !matches!(
                    item.relationship_type.as_str(),
                    "CONTAINS"
                        | "INFERRED FROM"
                        | "SELECTED FROM"
                        | "HAS CONCEPT MOD"
                        | "HAS PROPERTIES"
                        | "HAS OBS CONTEXT"
                        | "HAS ACQ CONTEXT"
                )
            {
                fail(if item.relationship_type.starts_with("R-") {
                    "relationship.reference"
                } else {
                    "relationship"
                });
            }
            if !item.referenced_content_item_identifier.is_empty() {
                for &code in &references[index] {
                    fail(code)
                }
                continue;
            }
            if item.concept_name.empty()
                && !matches!(
                    item.value_type.as_str(),
                    "IMAGE" | "COMPOSITE" | "WAVEFORM" | "SCOORD" | "SCOORD3D" | "TCOORD"
                )
            {
                fail("concept")
            }
            let referenced = match item.value_type.as_str() {
                "IMAGE" => Some((&item.image.sop_class_uid, &item.image.sop_instance_uid)),
                "COMPOSITE" => Some((
                    &item.composite.sop_class_uid,
                    &item.composite.sop_instance_uid,
                )),
                "WAVEFORM" => Some((
                    &item.waveform.composite.sop_class_uid,
                    &item.waveform.composite.sop_instance_uid,
                )),
                _ => None,
            };
            if let Some((class, id)) = referenced {
                if class.is_empty() || id.is_empty() {
                    fail("reference")
                } else {
                    evidence = true;
                }
            }
            match item.value_type.as_str() {
                "TEXT" if item.text.is_empty() => fail("text"),
                "NUM" => {
                    if sop == super::BASIC_TEXT_SR_STORAGE {
                        fail("type")
                    }
                    match &item.measurement {
                        None if item.numeric_value_qualifier.empty() => {
                            fail("number");
                            fail("units")
                        }
                        Some(m) => {
                            if !m.value.is_finite() {
                                fail("number")
                            }
                            if m.units.empty() {
                                fail("units")
                            } else if m.units.coding_scheme_designator != "UCUM" {
                                fail("units.scheme")
                            }
                        }
                        _ => {}
                    }
                }
                "TCOORD" => {
                    let t = &item.temporal;
                    let counts = [
                        t.sample_positions.len(),
                        t.time_offsets.len(),
                        t.date_times.len(),
                    ];
                    let n = counts.into_iter().max().unwrap_or_default();
                    if counts.into_iter().filter(|&len| len > 0).count() != 1
                        || !match t.range_type.as_str() {
                            "POINT" | "BEGIN" | "END" => n == 1,
                            "MULTIPOINT" => n > 0,
                            "SEGMENT" => n == 2,
                            "MULTISEGMENT" => n > 0 && n.is_multiple_of(2),
                            _ => false,
                        }
                        || t.time_offsets.iter().any(|x| !x.is_finite())
                    {
                        fail("temporal")
                    }
                }
                "SCOORD3D" => {
                    if sop != "1.2.840.10008.5.1.4.1.1.88.34" {
                        fail("type")
                    }
                    let g = &item.spatial3d;
                    if g.frame_of_reference_uid.is_empty() {
                        fail("frame")
                    }
                    if !spatial_points(
                        &g.graphic_type,
                        &g.coordinates
                            .iter()
                            .flat_map(|p| [p.x, p.y, p.z])
                            .collect::<Vec<_>>(),
                    ) {
                        fail("graphic")
                    }
                }
                _ => {}
            }
        }
        if !evidence && sop == "1.2.840.10008.5.1.4.1.1.88.59" {
            issues.push(Problem {
                index: 0,
                code: "evidence",
            })
        }
        issues
    }
}
impl Tree {
    fn reference_issues(&self, sop: &str) -> Vec<Vec<&'static str>> {
        if self
            .0
            .iter()
            .all(|n| n.item.referenced_content_item_identifier.is_empty())
        {
            return vec![];
        }
        let count = self.0.len();
        let mut problems = vec![vec![]; count];
        let mut edges = vec![vec![]; count];
        for (index, node) in self.0.iter().enumerate() {
            if let Some(parent) = node.parent {
                edges[parent].push(index);
            }
        }
        let mut links = vec![];
        for (index, node) in self.0.iter().enumerate() {
            let path = &node.item.referenced_content_item_identifier;
            if path.is_empty() {
                continue;
            }
            if !matches!(
                sop,
                "1.2.840.10008.5.1.4.1.1.88.33" | "1.2.840.10008.5.1.4.1.1.88.34"
            ) || !matches!(
                node.item.relationship_type.as_str(),
                "INFERRED FROM"
                    | "SELECTED FROM"
                    | "HAS PROPERTIES"
                    | "HAS OBS CONTEXT"
                    | "HAS ACQ CONTEXT"
            ) {
                problems[index].push("reference.forbidden");
            }
            let target = path.strip_prefix(&[1]).and_then(|steps| {
                steps.iter().try_fold(0usize, |parent, step| {
                    edges[parent].get(step.checked_sub(1)? as usize).copied()
                })
            });
            let Some(target) = target else {
                problems[index].push("reference.missing");
                continue;
            };
            if target <= index && index < self.0[target].end {
                problems[index].push("reference.ancestor");
                continue;
            }
            if !self.0[target]
                .item
                .referenced_content_item_identifier
                .is_empty()
            {
                problems[index].push("reference.indirect");
            }
            links.push((index, target));
        }
        if links.is_empty() {
            return problems;
        }
        for &(from, to) in &links {
            edges[from].push(to)
        }
        let mut reverse = vec![vec![]; count];
        for (from, children) in edges.iter().enumerate() {
            for &to in children {
                reverse[to].push(from)
            }
        }
        let mut end_order = Vec::with_capacity(count);
        let mut visited = vec![false; count];
        let mut pending = vec![(0, false)];
        while let Some((i, exit)) = pending.pop() {
            if exit {
                end_order.push(i)
            } else if !std::mem::replace(&mut visited[i], true) {
                pending.push((i, true));
                pending.extend(edges[i].iter().map(|&j| (j, false)));
            }
        }
        let mut component = vec![usize::MAX; count];
        for &start in end_order.iter().rev() {
            if component[start] != usize::MAX {
                continue;
            }
            let mut queue = vec![start];
            while let Some(n) = queue.pop() {
                if component[n] == usize::MAX {
                    component[n] = start;
                    queue.extend(reverse[n].iter().copied());
                }
            }
        }
        for (from, to) in links {
            if component[from] == component[to] {
                problems[from].push("reference.cycle");
            }
        }
        problems
    }
}
#[derive(Debug)]
pub enum EncodeError {
    Content(Vec<Problem>),
    Syntax(SrError),
}
pub struct Selection<'a> {
    pub evidence: Vec<&'a ImageReference>,
    pub all: Vec<&'a ImageReference>,
}
impl Tree {
    pub fn selection<'a>(&'a self, evidence: &'a [ImageReference]) -> Selection<'a> {
        let mut locations = HashSet::new();
        let mut seen = HashSet::new();
        let mut all = Vec::new();
        for r in evidence {
            if locations.insert((
                &r.study_instance_uid,
                &r.series_instance_uid,
                &r.sop_class_uid,
                &r.sop_instance_uid,
                &r.frames,
            )) {
                seen.insert((&r.sop_class_uid, &r.sop_instance_uid, &r.frames));
                all.push(r);
            }
        }
        let evidence = all.clone();
        for r in self.sources(0) {
            if seen.insert((&r.sop_class_uid, &r.sop_instance_uid, &r.frames)) {
                all.push(r)
            }
        }
        Selection { evidence, all }
    }
    pub fn checked_encode(&self, sop: &str, template: &str) -> Result<Encoded, EncodeError> {
        let problems = self.problems(sop, template);
        if !problems.is_empty() {
            return Err(EncodeError::Content(problems));
        }
        self.encode().map_err(EncodeError::Syntax)
    }
}
