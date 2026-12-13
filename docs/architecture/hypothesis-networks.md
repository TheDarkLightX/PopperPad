# Hypothesis networks

**Design proposal.** Build a read-only research map from a verified pad
snapshot. A useful first question is “If I withdraw this premise, which
claims do I need to recheck, and which still have an independent route?”

## One example

A lab claims that a change made a computation faster. Its first argument
requires both a fair comparison and a lower measured time. A separate
replication supplies a second argument for the same conclusion.

```mermaid
flowchart LR
  A[Same workload] --> R1{Comparison}
  B[Lower time] --> R1
  R1 --> C[Speedup]
  D[Independent replication] --> R2{Replication}
  R2 --> C
```

If the workloads differed, the comparison needs review. The replication
is still visible. If both relied on the same dataset or verifier, show
that shared dependency before calling the routes independent. The status
of the speedup claim continues to come from its own scoped evidence.

## Representation

Use a **directed hypergraph** stored as a bipartite graph. Each inference
is an immutable object with all premises, one conclusion, a context,
source anchors and checks for the inference itself. The premises of one
inference form an AND group. Multiple inferences reaching the same claim
represent OR alternatives. Two ordinary edges to the same destination
cannot distinguish these cases.

- A claim key is `(hypothesis_ref, context_ref)`. Keep null distinct.
  Revisions keep separate identities. Cross-context arguments require
  explicit transfer obligations.
- A proposed inference records premise keys, conclusion key, relation,
  source byte ranges and source hashes, and any obligation recipe refs.
  Hash the canonical object. Sort and deduplicate unordered inputs and
  preserve any operand roles. Keep proposals separate from admitted links.
- Store references in the append-only pad. Derive dense IDs for a single
  head and policy. In Rust, use a `BTreeMap<ClaimKey, ClaimId>`, a
  `Vec<Inference>` and two reverse indexes of type `Vec<Vec<InferenceId>>`.
  One lists the inferences using a given premise. One lists the arguments
  concluding a given claim. Keep an additional source-to-claim index for
  provenance. Never persist a dense ID across snapshots.
- Maintain a count of unsatisfied premises per inference. Changing one
  claim updates its incident inferences. A queue and visited set can
  collect possibly affected downstream claims in time linear in the
  visited nodes and incidences. Mark cycles explicitly. Cycles supply no
  initial evidence. Handle retractions and disputes by recomputing the
  affected region against independently admitted evidence.

## What can be generated

| Input | Automatic output | What needs review |
| --- | --- | --- |
| Existing pad | Typed evidence links, revisions, declared dependencies and shared recipes or artifacts | Joint versus alternative dependencies, actual independence and context transfers |
| Imported papers | Citation paths and source records from the existing [literature adapter](../literature-import-adapter.md) | Any claim inferred from the papers. Citations retain triage-only status. |
| LLM over selected text | Draft hypotheses, grouped premises, proposed counterexamples, source spans and possible tests | Whether the text entails the proposed relation and whether the check tests that claim |

The current `depends_on` edge has no inference group. Preserve its original
direction and show it as a declared dependency until the author specifies
the grouping. Never silently convert a citation, topic match, co-occurrence
or similarity score into a premise.

For model-assisted generation, process only the selected sources. Default
to local processing for private pads. Record the source digest, exact byte
span, model and extraction version. Validate offsets and quoted bytes,
check referenced objects and scopes, and merge exact duplicates before
presenting the proposal. A valid quotation alone cannot establish an
implication. Show the original text beside the proposed link and offer
accept, edit and dismiss. Preserve the review decision in a separate
record. Accepting a link adds structure. Only admissible evidence can
change scientific status. Model output never runs a recipe.

## First useful automation

1. Given two log heads, list changed premises, affected arguments and
   remaining alternatives. Show the shortest explanation path to each
   affected conclusion and links to its source and evidence.
2. For each eligible check, count the distinct conclusions that would gain
   a ready route if this check supplied the last missing premise. Show
   this as a conditional impact estimate. A refutation can separately
   identify the arguments it would put in doubt.
3. Start with this value as an optional explanation alongside `next`.
   Two checks may unlock the same conclusion, or unlock it only together.
   The current additive planner cannot sum those scores safely. For a
   bounded batch, enumerate full choices and compare the union of newly
   ready conclusions. Require a new equivalence test before optimizing.

Start with hand-labelled networks covering a chain, joint premises,
alternative arguments, shared evidence, a cycle, a context change and a
withdrawn premise. Compare automatic projection alone with the same
projection plus model proposals on previously unseen papers. Measure
correct grouped links, unsupported suggestions, missed dependencies,
review time and time to a useful check. Verify that a proposal alone
never changes status, the outbox or the set of executable recipes.
