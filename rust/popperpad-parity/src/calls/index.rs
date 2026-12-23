use crate::arguments::{list, map};
use crate::{text, Answer};
use popperpad_core::index::{edge_targets, semantic_adjacency, PadIndex};
use popperpad_core::json::Map;
use popperpad_core::log::mapping;
use popperpad_core::{object, Json, Result};
use std::collections::BTreeMap;

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    match call {
        "run" => Shell::default().run(map(&arguments[0]), list(&arguments[1])),
        _ => panic!("no such call: index.{call}"),
    }
}

type Targets = BTreeMap<String, Vec<String>>;
type Adjacency = BTreeMap<String, Vec<[String; 2]>>;

/// An index beside a store. It reads the edges when they are first needed, and again after a new edge record.
#[derive(Default)]
struct Shell {
    index: PadIndex,
    targets: Option<Targets>,
    adjacency: Option<Adjacency>,
}

impl Shell {
    fn run(&mut self, named: &Map, steps: &[Json]) -> Answer {
        let shown = steps.iter().filter_map(|step| {
            let step = list(step);
            let last = text(&step[step.len() - 1]);
            let given = named.get(last).unwrap_or(&Json::Null);
            self.step(step, given).transpose()
        });
        Ok(shown.collect::<Result<Vec<_>>>()?.into())
    }

    fn step(&mut self, step: &[Json], given: &Json) -> Result<Option<Json>> {
        Ok(match text(&step[0]) {
            "insert" => {
                if self.index.insert(map(given)) {
                    (self.targets, self.adjacency) = (None, None);
                }
                None
            }
            "rebuild" => {
                let index = PadIndex::rebuild_from_log(list(given).iter().map(map));
                *self = Self {
                    index,
                    ..Self::default()
                };
                None
            }
            "schema" => {
                let refs = self.index.refs_by_schema(text(&step[1]));
                Some(refs.collect::<Vec<_>>().into())
            }
            "targets" => Some(self.targets(text(&step[1]), map(given))?),
            _ => Some(self.adjacency(map(given))?),
        })
    }

    fn targets(&mut self, target: &str, store: &Map) -> Answer {
        let asked = self.asked(self.targets.is_some());
        let edges = read(&asked, store)?;
        let targets = self.targets.get_or_insert_with(|| {
            edge_targets(edges)
                .into_iter()
                .map(|(target, refs)| {
                    let refs = refs.into_iter().map(str::to_owned);
                    (target.to_owned(), refs.collect())
                })
                .collect()
        });
        let answer = targets.get(target).cloned().unwrap_or_default();
        Ok(object! {"asked" => asked, "answer" => answer})
    }

    fn adjacency(&mut self, store: &Map) -> Answer {
        let asked = self.asked(self.adjacency.is_some());
        let edges = read(&asked, store)?;
        let adjacency = self.adjacency.get_or_insert_with(|| {
            semantic_adjacency(edges)
                .into_iter()
                .map(|(node, ways)| {
                    let mut ways: Vec<[String; 2]> = ways
                        .into_iter()
                        .map(|(edge, next)| [edge.to_owned(), next.to_owned()])
                        .collect();
                    ways.sort();
                    (node.to_owned(), ways)
                })
                .collect()
        });
        let answer: Map = adjacency
            .iter()
            .map(|(node, ways)| {
                let ways: Vec<Vec<String>> = ways.iter().map(|way| way.to_vec()).collect();
                (node.clone(), ways.into())
            })
            .collect();
        Ok(object! {"asked" => asked, "answer" => answer})
    }

    fn asked(&self, is_known: bool) -> Vec<String> {
        match is_known {
            true => Vec::new(),
            false => self.index.edge_refs().iter().cloned().collect(),
        }
    }
}

/// The stored edges. Anything else in the place of an edge is an error, as it is for the reference.
fn read<'a>(refs: &'a [String], store: &'a Map) -> Result<Vec<(&'a str, &'a Map)>> {
    refs.iter()
        .filter_map(|edge| {
            Some((
                edge.as_str(),
                store.get(edge).filter(|edge| !edge.is_null())?,
            ))
        })
        .map(|(reference, edge)| Ok((reference, mapping(edge)?)))
        .collect()
}
