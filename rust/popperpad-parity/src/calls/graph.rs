use crate::arguments::{flag, list, map, optional_text, texts};
use crate::{text, Answer};
use popperpad_core::graph::{
    derive_status, find_transfer_paths, objects, EvidenceRecord, Obligation, RecipeRecord,
    SemanticEdge, Side, StatusResult, StatusSnapshot, TransferPath, TransferSnapshot, TruthEdge,
};
use popperpad_core::json::Map;
use popperpad_core::provenance::{derive_provenance, ItemKind, ProvenanceResult, SideProvenance};
use popperpad_core::{object, Json, Result};
use std::collections::BTreeSet;

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    Ok(match call {
        "status" => show_status(derive_status(&snapshot(arguments)?)),
        "provenance" => show_provenance(derive_provenance(&snapshot(arguments)?)),
        "paths" => paths(arguments)?,
        "object_snapshot" => show_snapshot(&Given::new(arguments).read(objects::status_snapshot)?),
        "object_status" => show_status(Given::new(arguments).read(objects::compute_status)?),
        "object_provenance" => {
            show_provenance(Given::new(arguments).read(objects::compute_provenance)?)
        }
        "object_paths" => object_paths(arguments)?,
        "objects_by_schema" => objects_by_schema(arguments),
        _ => panic!("no such call: graph.{call}"),
    })
}

fn snapshot(arguments: &[Json]) -> Result<StatusSnapshot> {
    let edge = |edge: &Json| {
        let edge = list(edge);
        TruthEdge::new(
            text(&edge[0]),
            Side::parse(text(&edge[1])).expect("a side"),
            text(&edge[2]),
            text(&edge[3]),
            optional_text(&edge[4]),
            texts(&edge[5]),
        )
    };
    let recipe = |recipe: &Json| RecipeRecord::new(text(&list(recipe)[0]), text(&list(recipe)[1]));
    StatusSnapshot::new(
        text(&arguments[0]),
        optional_text(&arguments[1]),
        texts(&arguments[2]),
        list(&arguments[3])
            .iter()
            .map(edge)
            .collect::<Result<_>>()?,
        evidence(&arguments[4])?,
        list(&arguments[5])
            .iter()
            .map(recipe)
            .collect::<Result<_>>()?,
    )
}

fn evidence(records: &Json) -> Result<Vec<EvidenceRecord>> {
    let record = |record: &Json| {
        let record = list(record);
        EvidenceRecord::new(
            text(&record[0]),
            text(&record[1]),
            optional_text(&record[2]),
            texts(&record[3]),
            text(&record[4]),
        )
    };
    list(records).iter().map(record).collect()
}

pub fn show_status(result: StatusResult) -> Json {
    object! {"state" => result.state, "supports" => result.supports, "refutes" => result.refutes}
}

pub fn show_provenance(result: ProvenanceResult) -> Json {
    let changes = result.changes.iter().map(|change| {
        object! {
            "side" => change.side,
            "kind" => change.kind,
            "items" => change.items.clone(),
            "to_state" => change.to_state,
        }
    });
    object! {
        "state" => result.state,
        "supports" => show_side(&result.supports),
        "refutes" => show_side(&result.refutes),
        "changes" => changes.collect::<Vec<_>>(),
        "smallest_change" => result.smallest_change(),
    }
}

fn show_side(side: &SideProvenance) -> Json {
    let derivations = side.derivations().iter().map(|one| {
        object! {
            "edge_ref" => one.item(ItemKind::Edge),
            "evidence_ref" => one.item(ItemKind::Evidence),
            "recipe_ref" => one.item(ItemKind::Recipe),
            "source_ref" => one.item(ItemKind::Source),
        }
    });
    let cuts = side.cuts().iter().map(|cut| {
        object! {
            "kind" => cut.kind,
            "items" => cut.items.clone(),
            "shared" => cut.shared().to_vec(),
            "size" => side.cut(cut.kind).size(),
        }
    });
    let single = side.single_points_of_failure().map(|cut| cut.kind);
    object! {
        "side" => side.side(),
        "derivations" => derivations.collect::<Vec<_>>(),
        "cuts" => cuts.collect::<Vec<_>>(),
        "single_points_of_failure" => single.collect::<Vec<_>>(),
    }
}

fn paths(arguments: &[Json]) -> Answer {
    let obligation =
        |needed: &Json| Obligation::new(text(&list(needed)[0]), text(&list(needed)[1]));
    let edge = |edge: &Json| {
        let edge = list(edge);
        SemanticEdge::new(
            text(&edge[0]),
            text(&edge[1]),
            text(&edge[2]),
            text(&edge[3]),
            list(&edge[4])
                .iter()
                .map(obligation)
                .collect::<Result<_>>()?,
            texts(&edge[5]),
        )
    };
    let snapshot = TransferSnapshot {
        edges: list(&arguments[0])
            .iter()
            .map(edge)
            .collect::<Result<_>>()?,
        evidence: evidence(&arguments[1])?,
    };
    let found = find_transfer_paths(
        &snapshot,
        text(&arguments[2]),
        text(&arguments[3]),
        depth(&arguments[4]),
        flag(&arguments[5]),
    )?;
    let show = |path: &TransferPath| {
        let open = path.obligations_open.iter().map(|open| {
            object! {
                "edge_ref" => &open.edge_ref,
                "obligation_id" => &open.obligation_id,
                "recipe_ref" => &open.recipe_ref,
            }
        });
        object! {"edge_refs" => path.edge_refs.clone(), "obligations_open" => open.collect::<Vec<_>>()}
    };
    Ok(found.iter().map(show).collect::<Vec<_>>().into())
}

/// A depth that does not fit is out of bounds, like the smallest one that does.
fn depth(value: &Json) -> i64 {
    let depth = value.as_int().expect("an integer argument");
    depth.try_into().unwrap_or(i64::MIN)
}

fn pairs(edges: &Json) -> Vec<(&str, &Map)> {
    list(edges)
        .iter()
        .map(|pair| (text(&list(pair)[0]), map(&list(pair)[1])))
        .collect()
}

/// The arguments of the calls that read a status snapshot from objects.
struct Given<'a> {
    edges: Vec<(&'a str, &'a Map)>,
    hyp_ref: &'a str,
    context_ref: Option<&'a str>,
    objects: &'a Map,
    accepted_recipe_refs: BTreeSet<String>,
}

type Read<T> = fn(&[(&str, &Map)], &str, Option<&str>, &Map, &BTreeSet<String>) -> Result<T>;

impl<'a> Given<'a> {
    fn new(arguments: &'a [Json]) -> Self {
        Self {
            edges: pairs(&arguments[0]),
            hyp_ref: text(&arguments[1]),
            context_ref: optional_text(&arguments[2]),
            objects: map(&arguments[3]),
            accepted_recipe_refs: texts(&arguments[4]),
        }
    }

    fn read<T>(&self, read: Read<T>) -> Result<T> {
        read(
            &self.edges,
            self.hyp_ref,
            self.context_ref,
            self.objects,
            &self.accepted_recipe_refs,
        )
    }
}

fn show_snapshot(snapshot: &StatusSnapshot) -> Json {
    let edges = snapshot.edges().iter().map(|edge| {
        object! {
            "ref" => edge.reference(),
            "kind" => edge.kind(),
            "from_ref" => edge.from_ref(),
            "to_ref" => edge.to_ref(),
            "context_ref" => edge.context_ref(),
            "evidence_refs" => edge.evidence_refs().to_vec(),
        }
    });
    let evidence = snapshot.evidence().iter().map(|record| {
        object! {
            "ref" => record.reference(),
            "recipe_ref" => record.recipe_ref(),
            "context_ref" => record.context_ref(),
            "subject_refs" => record.subject_refs().to_vec(),
            "status" => record.status(),
        }
    });
    let recipes = snapshot.recipes().iter().map(|recipe| {
        object! {"ref" => recipe.reference(), "verdict_on_pass" => recipe.verdict_on_pass()}
    });
    let accepted = snapshot.accepted_recipe_refs().iter();
    object! {
        "hypothesis_ref" => snapshot.hypothesis_ref(),
        "context_ref" => snapshot.context_ref(),
        "accepted_recipe_refs" => accepted.collect::<Vec<_>>(),
        "edges" => edges.collect::<Vec<_>>(),
        "evidence" => evidence.collect::<Vec<_>>(),
        "recipes" => recipes.collect::<Vec<_>>(),
    }
}

fn object_paths(arguments: &[Json]) -> Answer {
    let edges = pairs(&arguments[0]);
    let paths = objects::find_transfer_paths(
        &edges,
        text(&arguments[1]),
        text(&arguments[2]),
        depth(&arguments[3]),
        flag(&arguments[4]),
        map(&arguments[5]),
    )?;
    let asked: Vec<String> = objects::transfer_evidence_refs(&edges)?
        .into_iter()
        .collect();
    Ok(object! {"asked" => asked, "paths" => paths})
}

fn objects_by_schema(arguments: &[Json]) -> Json {
    let stored = map(&arguments[1]);
    let records = list(&arguments[0]).iter().map(map);
    objects::object_refs_by_schema(records, text(&arguments[2]))
        .filter_map(|reference| Some((reference, stored.get(reference)?)))
        .filter(|(_, object)| object.as_object().is_some())
        .map(|(reference, object)| Json::Array(vec![reference.into(), object.clone()]))
        .collect::<Vec<_>>()
        .into()
}
