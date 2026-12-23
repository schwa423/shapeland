# Text for Apple's Feedback Assistant (draft, not submitted)

**Title:** Metal compute kernels with integer arithmetic only return wrong
results on M1 Max: one varies between identical dispatches, two are
repeatably wrong

**Area:** Metal. **Type:** Incorrect or unexpected behaviour.

**Description**

Three small compute kernels give wrong results on an Apple M1 Max with
macOS 26.6.2 (25G83). They use integer arithmetic only: no floating
point, no atomics, no threadgroup memory, no data shared between threads.
Each thread writes one 32-bit word of its own. The sample program runs
each kernel twice in one command buffer over the same inputs, and compares
the two outputs with each other and with the same functions compiled for
the CPU.

1. `repeat.metal`: **two identical dispatches give different results** (0
   to 4 of 384,000 words, varying from run to run), and 63 to 67 words
   differ from the CPU. The kernel holds a
   function marked `noinline`, `wide_divide`, which no input of the test
   reaches. With the function inlined instead (`./repeat INLINED`) every
   result is right. **It does not need load:** one of the failing groups
   dispatched alone, a single threadgroup, is wrong at the same thread
   with the same value in 100 dispatches of 100 (`ONE=963 ./repeat`). Of
   12 failing groups tried so, 11 were. The variation shows up when many
   groups run at once: of 2,000 copies of one group in a dispatch, 0 to 4%
   come out right.
2. `quotient_call.metal`: 3,712 of 384,000 words differ from the CPU, the
   same in every run. The same unreached `noinline` function is present;
   inlined, every result is right.
3. `inlined.metal`: no such function. With negative coordinates in the
   input (`NEGATIVE=1 ./inlined`), 182 of 384,000 words differ from the
   CPU, the same in every run. With coordinates from zero up, every result
   is right.

Where we could tell, the wrong value in 2 and 3 is `n / w` where the
source says `mulhi(n, 0xffffffffu / w)`. The two are not equal: the second
is one less where n is a multiple of w. This looks as if the multiply by
the reciprocal is recognised as a division and replaced by one. That is an
inference from the outputs; we have not looked at the compiled code. We
have no explanation for the variation in 1.

**Steps to reproduce**

Unpack the attached archive and, in its folder:

    for k in repeat quotient_call inlined; do
      clang++ -x objective-c++ -std=c++17 -fobjc-arc -O1 \
        -DTEST_FILE="\"$k.metal\"" \
        -framework Foundation -framework Metal host.mm -o $k
    done
    ./repeat
    ./repeat INLINED
    ONE=963 ./repeat
    ONE=963 ./repeat INLINED
    ./quotient_call
    ./quotient_call INLINED
    NEGATIVE=1 ./inlined
    ./inlined

Each program prints eight pairs, one a run (with `ONE=963`, one line on
that group alone): words that differ between the
two dispatches, then words that differ from the CPU.

**Expected:** `0/0` eight times from the six commands without `ONE`, and
`all right` from the two with it.

**Actual:** `./repeat` prints pairs that change from run to run, for
example `0/67 2/65 2/66 1/66`; `./quotient_call` prints `0/3712`; `NEGATIVE=1 ./inlined` prints
`0/182`; `ONE=963 ./repeat` prints that thread 32 is wrong 100 times. The
others print what is expected.

**Configuration:** Apple M1 Max, macOS 26.6.2 (25G83). Not tried on another
GPU or another version of macOS.

**With validation:** the Metal API validation layer
(`MTL_DEBUG_LAYER=1`) reports nothing and changes nothing. With shader
validation (`MTL_SHADER_VALIDATION=1`), which reports nothing either,
`repeat` and `quotient_call` give right results; `NEGATIVE=1 ./inlined`
is still wrong, in 187 words in place of 182.

**Impact:** a kernel can be wrong without any error, and a test run under
shader validation can pass while the same kernel is wrong without it. We
work round it by having no `noinline` functions in kernels and by not
writing a reciprocal as `mulhi`.
