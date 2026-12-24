# pad: what one more dispatch costs in a real frame (probe, never merged)

The measurement of section 1 of `research/spinext-fewer-dispatches.md`,
on branch `probe-pad`. A throwaway probe: a hook that encodes k extra
one-thread dispatches of a kernel that returns at once, in the frame's
own encoders. Arms: k = 0; k = 40 interleaved, one after each of the
first 40 real dispatches; k = 40 appended after the last. Scenes and
rows as that section names them.

- The hook is off unless an environment variable read once at start asks
  for it. With it off, the frame's encoding is today's.
- Pixels are compared with k = 0 in each arm, once, before any timing.
- One binary for all arms if the harness can alternate them in one run;
  otherwise say how the arms are alternated so that drift hits all alike.
- The builder makes smoke runs only. The judged run is the main
  session's, on a quiet machine: give its exact command and its length,
  ten minutes at most.
