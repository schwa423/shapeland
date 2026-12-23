Wrong results from three small Metal compute kernels, against the same
functions compiled for the CPU. Integer arithmetic only.

Build and run (in this directory):
  for k in repeat quotient_call inlined; do
    clang++ -x objective-c++ -std=c++17 -fobjc-arc -O1 -DTEST_FILE="\"$k.metal\"" \
      -framework Foundation -framework Metal host.mm -o $k
  done
  ./repeat                  # two equal dispatches differ in 0 to 4 words
  ./repeat INLINED          # 0 differ, 0 from the CPU
  ONE=963 ./repeat          # one failing group alone: wrong 100 times of 100
  ./quotient_call           # 3,712 words differ from the CPU, every run alike
  ./quotient_call INLINED   # 0
  NEGATIVE=1 ./inlined      # 182 words differ from the CPU, every run alike
  ./inlined                 # 0

repeat.metal, quotient_call.metal: hold a noinline function, wide_divide,
that no input here reaches. inlined.metal has no such function; it is wrong
only when the coordinates start below zero. Where we could tell, the wrong
value is n / w in place of mulhi(n, 0xffffffffu / w), one more where n is a
multiple of w.
ProductVersion:		26.6.2
BuildVersion:		25G83
Apple M1 Max
