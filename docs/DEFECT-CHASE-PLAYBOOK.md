# DEFECT-CHASE PLAYBOOK

The nine-probe arc that closed defect #8 (2026-12-21/22), generalized.
Use it whenever a crash or corruption resists a first look.

## Principle
Every probe must be able to **falsify** a hypothesis. A chase that only
adds evidence without eliminating candidates is archaeology; a chase that
eliminates one hypothesis per probe converges.

## The ladder (cheapest discriminating probe first)

1. **Reproduce deterministically.** Pin the seed, the workload order, the
   binary variant. A crash you can re-run is a crash you can bisect.
2. **Bisect the input.** Smallest prefix of the workload sequence that
   still crashes (churn → vec_matrix needed both; each alone passed).
3. **Convert UB into a bounded failure.** Add a guard at the suspect read
   (bounds-check before deref → return an error with values). A segfault
   becomes a diagnostic.
4. **Carry the site in the error.** `Oom(u8)` site ids beat counters:
   the value arrives *with* the failure, no post-mortem symbol lookup.
5. **Count, don't infer.** Per-site counters for every branch that can
   fail. If the failure's counter is zero, the site you suspected is
   exonerated by measurement.
6. **Ring-buffer the history.** Record the last N state writes (site, id,
   value) in a fixed no_std-safe ring; dump on abort. Histories distinguish
   "written wrong" from "read wrong".
7. **Shadow the model.** A test-side table of intended ownership
   (allocated/freed) catches double-alloc/double-free at the op, and a
   clean shadow *exonerates* those classes outright.
8. **Coherence-check the layers.** When two structures must agree
   (meta vs registry, list vs current), assert it and *heal with a counted
   record* rather than trusting or aborting.
9. **Read the counters after the heal.** A heal counter that cycles proves
   the underlying entry keeps coming back → find the producer (recycling,
   stale references), not the consumer.

## Anti-patterns that cost time in the #8 arc
- Chasing the crash site's registers instead of the state's producer.
- Assuming the first bad value was written by the code that reads it.
- Trusting a passing unit-level replica: the bench context (global
  install, std internals) was the missing ingredient.
- Reading logs produced by dead processes: check liveness first.

## Exit criteria
- Root cause stated as a mechanism with the counter evidence that proved it.
- Regression test red on the parent commit.
- The counters that proved it stay (POST-FIX-PROOF template).

## Stop rule (survey IV F#55)
If three consecutive probes fail to eliminate a hypothesis, stop probing
and switch tools: miri (aliasing), ASAN (OOB), hardware watchpoints
(the writer), or a shadow model (ownership). The #8 arc needed nine
probes because the early ones were all the same tool; the switch points
were where it converged.

## Time-box
A chase that outlives two sessions without a proven mechanism gets a
written WIP note (state, evidence, next probe) committed to the ledger
before the session ends. A chase that only lives in a session dies with
it.
