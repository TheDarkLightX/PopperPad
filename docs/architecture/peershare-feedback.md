# How much work should a machine offer?

Use verified requests for allocation and keep execution limits local. This
[experiment](../../models/peer_market/feedback.py) looks at a different
decision. If reports arrive late, how much capacity might be useful in
the next tick? No answer here can enable a worker, change its limits,
control cooling, create credit, or initiate network traffic.

## Local decision

Suppose a report of r ready jobs is a ticks old and has error at most b.
If at most eight jobs arrive per tick and we know s actual completions
since the report, the current queue lies between

    L = max(0, r - b - s)
    U = max(0, r + b + 8a - s).

This assumes one queue with no unknown departures, repeated completions or
dropped arrivals. A stranger's message alone cannot establish those facts.
We assume one job per slot here. In a heterogeneous pool an individual job
may take longer and require a particular device.

Let p be the last applied level and c the local cap. A hold or a report
older than two ticks resets the level and the remembered errors to zero.
Otherwise the allowed integer levels are in

    [min(c, max(0, p - 2)), min(c, p + 2)].

Cuts to c take effect immediately. The rise limit still applies when a
hold clears. These constants define a small model, independent of host
temperature and memory limits.

Suppose a waiting job costs four, an idle slot two, and changing one slot
costs one. Let d be actual demand. The best feasible choice knowing d in
advance is d projected into the allowed interval. Moving an extra slot
away from projected demand would cost at least two to save at most one.
The regret of choosing x is its cost minus that best feasible cost.

## From an interval to two candidates

Clip L and U to the allowed interval to get l and u. Moving actual demand
farther beyond a limit adds the same cost to every feasible choice. The
two endpoints suffice because the loss for overprovisioning decreases
with demand and the loss for underprovisioning increases. Write the worst
regret as

    |x-p| + max(2(x-l) - |l-p|, 4(u-x) - |u-p|).

To the left of the crossing, an extra slot improves the larger term by
four. To the right, removing one improves it by two. In either direction
the common movement term changes by at most one. Thus only two integer
choices can win.

    z = 2l + 4u + |l-p| - |u-p|
    x1 = floor(z / 6)
    x2 = min(u, x1 + 1)

Evaluate both. Prefer lower regret, then smaller change, then the lower
level. For example with p = 4, c = 8 and demand in [2, 6], the candidates
are 4 and 5. Worst regrets are 6 and 5, so choose 5. For a forced cap
drop the interval collapses to the cap.

After subtracting p the objective depends only on relative positions.
Outside forced drops there are just 15 ordered endpoint pairs in [-2, 2].
This shortcut preserves the one-step choice. A different cap tomorrow
still needs a fresh projection. The objective gives no guarantee on
long-run stability, strategic reports or future queue cost.

## Reproduce the comparison

Run from the checkout with the package and development dependencies installed.

```sh
python -m tools.measure_feedback
python -m pytest -q tests/test_peer_feedback.py
lean -j1 -DwarningAsError=true formal/PeerFeedback.lean
```

[The referee](../../tools/feedback_referee.py) independently enumerates
every demand and action on 7,371 intervals with p and c in 0..8 and
0 ≤ L ≤ U ≤ 12. The [Lean model](../../formal/PeerFeedback.lean)
covers the general integer argument. The
[finite decision checks](../../tools/peer_feedback.py) bind bounded
observations to source digests and require deliberately wrong replacements
to fail. These checks leave the Python interpreter and any connection to
physical resources outside the proof.

The [experiment](../../tools/measure_feedback.py) trains on seeds 0..7
for 48 ticks and tests on seeds 100..123 for 64 ticks each. Each rule
gets the same arrivals, sensor noise, report delay, caps, holds and service
availability. Its own completions change later observations. Scenarios
cover steps, reversals, bursts, sudden cuts, missed service, stale reports,
sparse arrivals and saturation. Scores are the accumulated cost above plus
twelve per job left at the end of each trace. Smaller is better.

The layered rule first chooses a column by report age and whether the
nonzero error changed sign. The second table returns an increment for the
current and two previous clipped errors. We tried all 3^6 = 729 mappings
to tracking, PI and PID, or 279,936 simulated training ticks. Six mappings
tied at 13,881. The first in lexicographic order tracks at ages zero and
one and uses PI at age two, independent of reversal. Training the mapping
costs considerably more than running a single fixed rule.

| Rule | Training | Fresh score | Waiting job-ticks | Idle slot-ticks | Changes in slots | Final jobs |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Two candidates | 13,303 | 59,226 | 12,330 | 2,740 | 1,186 | 270 |
| Aim for eight | 13,738 | 59,420 | 11,391 | 4,918 | 948 | 256 |
| Midpoint | 14,093 | 60,480 | 12,559 | 2,468 | 1,744 | 297 |
| Track report | 14,171 | 65,029 | 14,093 | 1,432 | 1,665 | 344 |
| Layered | 13,881 | 65,312 | 14,166 | 1,433 | 1,714 | 339 |
| Gompertz | 14,492 | 65,316 | 14,180 | 1,386 | 1,660 | 347 |
| P | 14,076 | 65,366 | 14,198 | 1,438 | 1,570 | 344 |
| Deadband | 14,088 | 65,548 | 14,232 | 1,484 | 1,572 | 340 |
| PI | 14,644 | 66,509 | 14,402 | 1,438 | 1,933 | 341 |
| PID | 15,543 | 72,145 | 15,687 | 1,498 | 2,033 | 364 |
| Subtract completions | 18,861 | 82,747 | 18,627 | 731 | 1,821 | 413 |
| Aim for four | 37,624 | 203,636 | 45,904 | 1,432 | 572 | 1,382 |

The two-candidate rule beat the eight-slot target on 9 of 24 traces and
lost on 15. A 194-point total advantage comes from saving 2,178 idle
slot-ticks while adding 939 waiting job-ticks, 238 changes and 14 final
jobs. A slightly different weighting could reverse the conclusion. The
layered rule beat direct tracking on nine traces, tied on four and lost
on eleven. Keep all of these methods experimental. Nothing here measures
real CPU time, power, money, network load or reliability.

Related work includes [regret under partial demand information](https://doi.org/10.1287/opre.1070.0486)
and [dynamic capacity provisioning](https://www.microsoft.com/en-us/research/publication/dynamic-right-sizing-for-power-proportional-data-centers/).
The assumptions and results above are specific to this experiment.
