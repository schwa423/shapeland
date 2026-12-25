## Input

- Tiger: 1 files, 1 with strokes; 52 strokes, 52 of them outlined bit for bit as the loader has them; 0 dots left out
- corpus: 665 files, 661 with strokes; 942 strokes, 942 of them outlined bit for bit as the loader has them; 48 dots left out
- set tiger: 52 strokes
- set tiger-curves: 336 strokes
- set corpus-curved: 61 strokes
- set corpus-straight: 83 strokes

## P1: edges and errors

Budget 0.0686 px. `miss` is the worst distance from the true edge to the
outline, for the side at minus / plus the normal, lines the right way only.

### tiger, 4 px a unit, 52 strokes

| route | edges | to kurbo | miss, px | any way | beyond, px | strokes over | holes | allocations a stroke |
|---|---|---|---|---|---|---|---|---|
| kurbo | 16320 | 1.000 | 0.0563 / 0.0581 | 0.0563 / 0.0581 | 1.5195 | 0 | 0 | 2.31 |
| kurbo, fit .003 | 16985 | 1.041 | 0.0597 / 0.0604 | 0.0597 / 0.0604 | 1.5195 | 0 | 0 | 2.94 |
| kurbo, fit .025 | 17711 | 1.085 | 0.0519 / 0.0532 | 0.0519 / 0.0532 | 1.5195 | 0 | 0 | 2.29 |
| kurbo, demo's | 17645 | 1.081 | 0.0560 / 0.0559 | 0.0560 / 0.0559 | 1.5195 | 0 | 0 | 3.02 |
| direct plain | 7456 | 0.457 | 0.0863 / 0.0863 | 0.0863 / 0.0811 | 1.5195 | 13 | 0 | 2.00 |
| direct | 7629 | 0.467 | 0.0863 / 0.0863 | 0.0863 / 0.0811 | 1.5195 | 13 | 0 | 2.00 |
| direct 1/16 | 7959 | 0.488 | 0.0733 / 0.0737 | 0.0733 / 0.0737 | 1.5195 | 12 | 0 | 2.00 |
| direct, no check | 7051 | 0.432 | 0.4672 / 0.5096 | 0.4672 / 0.5096 | 1.5195 | 50 | 2 | 2.00 |
| direct, three | 7693 | 0.471 | 0.0723 / 0.0715 | 0.0723 / 0.0715 | 1.5195 | 3 | 0 | 2.00 |
| direct, by path | 7629 | 0.467 | 0.0863 / 0.0863 | 0.0863 / 0.0811 | 1.5195 | 13 | 0 | 2.00 |

- Held against 78490 true edge points a route (3024 more lie inside the stroke) and 9669 points under the pen.
- direct plain: 336 curves, 3214 steps, 288 halvings, 0 tight steps, 0 cusps; corners: 0 at the crossing, 67 straight, 187 through the point.
- direct: 336 curves, 3212 steps, 286 halvings, 37 tight steps, 0 cusps; corners: 1 at the crossing, 4 straight, 249 through the point.
- direct 1/16: 336 curves, 3368 steps, 298 halvings, 45 tight steps, 0 cusps; corners: 1 at the crossing, 4 straight, 249 through the point.
- direct, no check: 336 curves, 2926 steps, 0 halvings, 35 tight steps, 0 cusps; corners: 1 at the crossing, 4 straight, 249 through the point.
- direct, three: 336 curves, 3244 steps, 318 halvings, 37 tight steps, 0 cusps; corners: 1 at the crossing, 4 straight, 249 through the point.
- The path itself by R19b's flattening: 7296 edges, twice that 14592.
- Fewest edges beside the curves within 0.0686 px: 5588 with each side's steps its own, 5704 with steps shared (compare 2 x steps above).

### tiger, 16 px a unit, 52 strokes

| route | edges | to kurbo | miss, px | any way | beyond, px | strokes over | holes | allocations a stroke |
|---|---|---|---|---|---|---|---|---|
| kurbo | 30655 | 1.000 | 0.0564 / 0.0565 | 0.0564 / 0.0565 | 6.0791 | 0 | 0 | 3.02 |
| kurbo, fit .003 | 31104 | 1.015 | 0.0623 / 0.0633 | 0.0623 / 0.0633 | 6.0791 | 0 | 0 | 3.92 |
| kurbo, fit .025 | 34438 | 1.123 | 0.0582 / 0.0574 | 0.0582 / 0.0574 | 6.0791 | 0 | 0 | 2.33 |
| kurbo, demo's | 30655 | 1.000 | 0.0564 / 0.0565 | 0.0564 / 0.0565 | 6.0791 | 0 | 0 | 3.02 |
| direct plain | 13988 | 0.456 | 0.0869 / 0.0876 | 0.0869 / 0.0876 | 6.0791 | 22 | 0 | 2.00 |
| direct | 14267 | 0.465 | 0.0869 / 0.0876 | 0.0869 / 0.0876 | 6.0791 | 22 | 0 | 2.00 |
| direct 1/16 | 14893 | 0.486 | 0.1289 / 0.1265 | 0.1289 / 0.1265 | 6.0791 | 26 | 0 | 2.00 |
| direct, no check | 12739 | 0.416 | 0.7617 / 0.8407 | 0.7617 / 0.8407 | 6.0791 | 52 | 4 | 2.00 |
| direct, three | 14351 | 0.468 | 0.0718 / 0.0716 | 0.0718 / 0.0716 | 6.0791 | 1 | 0 | 2.00 |
| direct, by path | 14267 | 0.465 | 0.0869 / 0.0876 | 0.0869 / 0.0876 | 6.0791 | 22 | 0 | 2.00 |

- Held against 149864 true edge points a route (4682 more lie inside the stroke) and 38330 points under the pen.
- direct plain: 336 curves, 6445 steps, 751 halvings, 0 tight steps, 0 cusps; corners: 0 at the crossing, 67 straight, 213 through the point.
- direct: 336 curves, 6443 steps, 749 halvings, 84 tight steps, 0 cusps; corners: 1 at the crossing, 4 straight, 275 through the point.
- direct 1/16: 336 curves, 6751 steps, 778 halvings, 89 tight steps, 0 cusps; corners: 1 at the crossing, 4 straight, 275 through the point.
- direct, no check: 336 curves, 5694 steps, 0 halvings, 74 tight steps, 0 cusps; corners: 1 at the crossing, 4 straight, 275 through the point.
- direct, three: 336 curves, 6485 steps, 791 halvings, 84 tight steps, 0 cusps; corners: 1 at the crossing, 4 straight, 275 through the point.
- The path itself by R19b's flattening: 14398 edges, twice that 28796.
- Fewest edges beside the curves within 0.0686 px: 10889 with each side's steps its own, 11116 with steps shared (compare 2 x steps above).

### tiger, 64 px a unit, 52 strokes

| route | edges | to kurbo | miss, px | any way | beyond, px | strokes over | holes | allocations a stroke |
|---|---|---|---|---|---|---|---|---|
| kurbo | 57893 | 1.000 | 0.0608 / 0.0580 | 0.0608 / 0.0580 | 24.3168 | 0 | 2 | 4.00 |
| kurbo, fit .003 | 54209 | 0.936 | 0.0646 / 0.0646 | 0.0646 / 0.0646 | 24.3168 | 0 | 2 | 4.29 |
| kurbo, fit .025 | 65948 | 1.139 | 0.0621 / 0.0551 | 0.0621 / 0.0551 | 24.3168 | 0 | 2 | 3.58 |
| kurbo, demo's | 57157 | 0.987 | 0.0575 / 0.0571 | 0.0575 / 0.0571 | 24.3168 | 0 | 2 | 4.31 |
| direct plain | 26886 | 0.464 | 0.1223 / 0.1217 | 0.1223 / 0.1217 | 24.3168 | 19 | 2 | 2.00 |
| direct | 27319 | 0.472 | 0.1223 / 0.1217 | 0.1223 / 0.1217 | 24.3168 | 19 | 0 | 2.00 |
| direct 1/16 | 28473 | 0.492 | 0.1162 / 0.1162 | 0.1162 / 0.1162 | 24.3168 | 21 | 0 | 2.00 |
| direct, no check | 24017 | 0.415 | 1.1802 / 1.3099 | 1.1802 / 1.3099 | 24.3168 | 52 | 10 | 2.00 |
| direct, three | 27385 | 0.473 | 0.0706 / 0.0691 | 0.0706 / 0.0691 | 24.3168 | 1 | 0 | 2.00 |
| direct, by path | 27319 | 0.472 | 0.1223 / 0.1217 | 0.1223 / 0.1217 | 24.3168 | 19 | 0 | 2.00 |

- Held against 297468 true edge points a route (8502 more lie inside the stroke) and 58949 points under the pen.
- direct plain: 336 curves, 12889 steps, 1635 halvings, 0 tight steps, 0 cusps; corners: 0 at the crossing, 67 straight, 217 through the point.
- direct: 336 curves, 12888 steps, 1634 halvings, 160 tight steps, 0 cusps; corners: 1 at the crossing, 4 straight, 279 through the point.
- direct 1/16: 336 curves, 13454 steps, 1669 halvings, 171 tight steps, 0 cusps; corners: 1 at the crossing, 4 straight, 279 through the point.
- direct, no check: 336 curves, 11254 steps, 0 halvings, 147 tight steps, 0 cusps; corners: 1 at the crossing, 4 straight, 279 through the point.
- direct, three: 336 curves, 12921 steps, 1667 halvings, 160 tight steps, 0 cusps; corners: 1 at the crossing, 4 straight, 279 through the point.
- The path itself by R19b's flattening: 28603 edges, twice that 57206.
- Fewest edges beside the curves within 0.0686 px: 21474 with each side's steps its own, 21952 with steps shared (compare 2 x steps above).

### tiger-curves, 4 px a unit, 336 strokes

| route | edges | to kurbo | miss, px | any way | beyond, px | strokes over | holes | allocations a stroke |
|---|---|---|---|---|---|---|---|---|
| kurbo | 15963 | 1.000 | 0.0563 / 0.0581 | 0.0563 / 0.0581 | 0.0580 | 0 | 63 | 2.10 |
| kurbo, fit .003 | 16569 | 1.038 | 0.0605 / 0.0604 | 0.0605 / 0.0604 | 0.0602 | 0 | 63 | 2.23 |
| kurbo, fit .025 | 17436 | 1.092 | 0.0519 / 0.0532 | 0.0519 / 0.0532 | 0.0509 | 0 | 64 | 2.05 |
| kurbo, demo's | 17219 | 1.079 | 0.0560 / 0.0559 | 0.0560 / 0.0559 | 0.0558 | 0 | 63 | 2.23 |
| direct plain | 7100 | 0.445 | 0.0863 / 0.0863 | 0.0863 / 0.0811 | 0.0803 | 39 | 63 | 2.00 |
| direct | 7214 | 0.452 | 0.0863 / 0.0863 | 0.0863 / 0.0811 | 0.0803 | 39 | 0 | 2.00 |
| direct 1/16 | 7544 | 0.473 | 0.0733 / 0.0737 | 0.0733 / 0.0737 | 0.0728 | 45 | 0 | 2.00 |
| direct, no check | 6636 | 0.416 | 0.4672 / 0.5096 | 0.4672 / 0.5096 | 0.4620 | 187 | 16 | 2.00 |
| direct, three | 7278 | 0.456 | 0.0723 / 0.0715 | 0.0723 / 0.0715 | 0.0711 | 7 | 0 | 2.00 |
| direct, by path | 7214 | 0.452 | 0.0863 / 0.0863 | 0.0863 / 0.0811 | 0.0803 | 39 | 0 | 2.00 |

- Held against 79569 true edge points a route (1225 more lie inside the stroke) and 73152 points under the pen.
- direct plain: 336 curves, 3214 steps, 288 halvings, 0 tight steps, 0 cusps; corners: 0 at the crossing, 0 straight, 0 through the point.
- direct: 336 curves, 3212 steps, 286 halvings, 37 tight steps, 0 cusps; corners: 0 at the crossing, 0 straight, 0 through the point.
- direct 1/16: 336 curves, 3368 steps, 298 halvings, 45 tight steps, 0 cusps; corners: 0 at the crossing, 0 straight, 0 through the point.
- direct, no check: 336 curves, 2926 steps, 0 halvings, 35 tight steps, 0 cusps; corners: 0 at the crossing, 0 straight, 0 through the point.
- direct, three: 336 curves, 3244 steps, 318 halvings, 37 tight steps, 0 cusps; corners: 0 at the crossing, 0 straight, 0 through the point.
- The path itself by R19b's flattening: 7273 edges, twice that 14546.
- Fewest edges beside the curves within 0.0686 px: 5588 with each side's steps its own, 5704 with steps shared (compare 2 x steps above).

### tiger-curves, 16 px a unit, 336 strokes

| route | edges | to kurbo | miss, px | any way | beyond, px | strokes over | holes | allocations a stroke |
|---|---|---|---|---|---|---|---|---|
| kurbo | 30229 | 1.000 | 0.0566 / 0.0566 | 0.0566 / 0.0566 | 0.0564 | 0 | 109 | 2.23 |
| kurbo, fit .003 | 30669 | 1.015 | 0.0636 / 0.0636 | 0.0636 / 0.0636 | 0.0635 | 0 | 110 | 2.39 |
| kurbo, fit .025 | 34048 | 1.126 | 0.0582 / 0.0574 | 0.0582 / 0.0574 | 0.0579 | 0 | 109 | 2.13 |
| kurbo, demo's | 30229 | 1.000 | 0.0566 / 0.0566 | 0.0566 / 0.0566 | 0.0564 | 0 | 109 | 2.23 |
| direct plain | 13562 | 0.449 | 0.0869 / 0.0876 | 0.0869 / 0.0876 | 0.0804 | 43 | 109 | 2.00 |
| direct | 13782 | 0.456 | 0.0869 / 0.0876 | 0.0869 / 0.0876 | 0.0804 | 43 | 0 | 2.00 |
| direct 1/16 | 14408 | 0.477 | 0.1289 / 0.1265 | 0.1289 / 0.1265 | 0.0889 | 54 | 0 | 2.00 |
| direct, no check | 12254 | 0.405 | 0.7617 / 0.8407 | 0.7617 / 0.8407 | 0.7616 | 283 | 26 | 2.00 |
| direct, three | 13866 | 0.459 | 0.0718 / 0.0716 | 0.0718 / 0.0716 | 0.0715 | 2 | 0 | 2.00 |
| direct, by path | 13782 | 0.456 | 0.0869 / 0.0876 | 0.0869 / 0.0876 | 0.0804 | 43 | 0 | 2.00 |

- Held against 152345 true edge points a route (1481 more lie inside the stroke) and 202755 points under the pen.
- direct plain: 336 curves, 6445 steps, 751 halvings, 0 tight steps, 0 cusps; corners: 0 at the crossing, 0 straight, 0 through the point.
- direct: 336 curves, 6443 steps, 749 halvings, 84 tight steps, 0 cusps; corners: 0 at the crossing, 0 straight, 0 through the point.
- direct 1/16: 336 curves, 6751 steps, 778 halvings, 89 tight steps, 0 cusps; corners: 0 at the crossing, 0 straight, 0 through the point.
- direct, no check: 336 curves, 5694 steps, 0 halvings, 74 tight steps, 0 cusps; corners: 0 at the crossing, 0 straight, 0 through the point.
- direct, three: 336 curves, 6485 steps, 791 halvings, 84 tight steps, 0 cusps; corners: 0 at the crossing, 0 straight, 0 through the point.
- The path itself by R19b's flattening: 14375 edges, twice that 28750.
- Fewest edges beside the curves within 0.0686 px: 10889 with each side's steps its own, 11116 with steps shared (compare 2 x steps above).

### tiger-curves, 64 px a unit, 336 strokes

| route | edges | to kurbo | miss, px | any way | beyond, px | strokes over | holes | allocations a stroke |
|---|---|---|---|---|---|---|---|---|
| kurbo | 57458 | 1.000 | 0.0608 / 0.0580 | 0.0608 / 0.0580 | 0.0578 | 0 | 396 | 2.39 |
| kurbo, fit .003 | 53686 | 0.934 | 0.0646 / 0.0646 | 0.0646 / 0.0646 | 0.0643 | 0 | 396 | 2.42 |
| kurbo, fit .025 | 65516 | 1.140 | 0.1274 / 0.0551 | 0.1274 / 0.0551 | 0.0547 | 1 | 396 | 2.32 |
| kurbo, demo's | 56626 | 0.986 | 0.0575 / 0.0575 | 0.0575 / 0.0575 | 0.0573 | 0 | 396 | 2.45 |
| direct plain | 26450 | 0.460 | 0.2197 / 0.1782 | 0.2197 / 0.1782 | 0.0968 | 34 | 396 | 2.00 |
| direct | 26824 | 0.467 | 0.2197 / 0.1782 | 0.2197 / 0.1782 | 0.0968 | 33 | 4 | 2.00 |
| direct 1/16 | 27978 | 0.487 | 0.2197 / 0.1782 | 0.2197 / 0.1782 | 0.0858 | 35 | 4 | 2.00 |
| direct, no check | 23522 | 0.409 | 1.1802 / 1.3099 | 1.1802 / 1.3099 | 1.1770 | 310 | 81 | 2.00 |
| direct, three | 26890 | 0.468 | 0.2197 / 0.1782 | 0.2197 / 0.1782 | 0.0685 | 7 | 4 | 2.00 |
| direct, by path | 26824 | 0.467 | 0.2197 / 0.1782 | 0.2197 / 0.1782 | 0.0968 | 33 | 4 | 2.00 |

- Held against 302689 true edge points a route (2561 more lie inside the stroke) and 389310 points under the pen.
- direct plain: 336 curves, 12889 steps, 1635 halvings, 0 tight steps, 0 cusps; corners: 0 at the crossing, 0 straight, 0 through the point.
- direct: 336 curves, 12888 steps, 1634 halvings, 160 tight steps, 0 cusps; corners: 0 at the crossing, 0 straight, 0 through the point.
- direct 1/16: 336 curves, 13454 steps, 1669 halvings, 171 tight steps, 0 cusps; corners: 0 at the crossing, 0 straight, 0 through the point.
- direct, no check: 336 curves, 11254 steps, 0 halvings, 147 tight steps, 0 cusps; corners: 0 at the crossing, 0 straight, 0 through the point.
- direct, three: 336 curves, 12921 steps, 1667 halvings, 160 tight steps, 0 cusps; corners: 0 at the crossing, 0 straight, 0 through the point.
- The path itself by R19b's flattening: 28580 edges, twice that 57160.
- Fewest edges beside the curves within 0.0686 px: 21474 with each side's steps its own, 21952 with steps shared (compare 2 x steps above).

### corpus-curved, 1 px a unit, 61 strokes

| route | edges | to kurbo | miss, px | any way | beyond, px | strokes over | holes | allocations a stroke |
|---|---|---|---|---|---|---|---|---|
| kurbo | 6123 | 1.000 | 0.0577 / 0.0581 | 0.0577 / 0.0581 | 0.0576 | 0 | 264 | 2.02 |
| kurbo, fit .003 | 5788 | 0.945 | 0.0641 / 0.0645 | 0.0641 / 0.0645 | 0.0633 | 0 | 264 | 2.07 |
| kurbo, fit .025 | 7080 | 1.156 | 0.0589 / 0.0572 | 0.0589 / 0.0572 | 0.0589 | 0 | 264 | 2.02 |
| kurbo, demo's | 6123 | 1.000 | 0.0577 / 0.0581 | 0.0577 / 0.0581 | 0.0576 | 0 | 264 | 2.02 |
| direct plain | 4632 | 0.756 | 0.0759 / 0.0775 | 0.0759 / 0.0775 | 0.0679 | 1 | 264 | 2.00 |
| direct | 4810 | 0.786 | 0.0759 / 0.0775 | 0.0759 / 0.0775 | 0.0679 | 1 | 0 | 2.00 |
| direct 1/16 | 4936 | 0.806 | 0.0757 / 0.0756 | 0.0757 / 0.0756 | 0.0615 | 1 | 0 | 2.00 |
| direct, no check | 4574 | 0.747 | 0.7082 / 0.7082 | 0.7082 / 0.7082 | 0.2231 | 19 | 38 | 2.00 |
| direct, three | 4812 | 0.786 | 0.0681 / 0.0682 | 0.0681 / 0.0682 | 0.0679 | 0 | 0 | 2.00 |
| direct, by path | 4810 | 0.786 | 0.0759 / 0.0775 | 0.0759 / 0.0775 | 0.0679 | 1 | 0 | 2.00 |

- Held against 49645 true edge points a route (1173 more lie inside the stroke) and 51678 points under the pen.
- direct plain: 237 curves, 2060 steps, 105 halvings, 0 tight steps, 0 cusps; corners: 0 at the crossing, 7 straight, 13 through the point.
- direct: 237 curves, 2057 steps, 102 halvings, 74 tight steps, 0 cusps; corners: 0 at the crossing, 5 straight, 15 through the point.
- direct 1/16: 237 curves, 2119 steps, 97 halvings, 74 tight steps, 0 cusps; corners: 0 at the crossing, 5 straight, 15 through the point.
- direct, no check: 237 curves, 1955 steps, 0 halvings, 58 tight steps, 0 cusps; corners: 0 at the crossing, 5 straight, 15 through the point.
- direct, three: 237 curves, 2058 steps, 103 halvings, 74 tight steps, 0 cusps; corners: 0 at the crossing, 5 straight, 15 through the point.
- The path itself by R19b's flattening: 3140 edges, twice that 6280.
- Fewest edges beside the curves within 0.0686 px: 3579 with each side's steps its own, 3664 with steps shared (compare 2 x steps above).

### corpus-curved, 4 px a unit, 61 strokes

| route | edges | to kurbo | miss, px | any way | beyond, px | strokes over | holes | allocations a stroke |
|---|---|---|---|---|---|---|---|---|
| kurbo | 11314 | 1.000 | 0.0593 / 0.0603 | 0.0593 / 0.0603 | 0.0600 | 0 | 374 | 2.07 |
| kurbo, fit .003 | 10616 | 0.938 | 0.0644 / 0.0643 | 0.0644 / 0.0643 | 0.0641 | 0 | 374 | 2.11 |
| kurbo, fit .025 | 13076 | 1.156 | 0.0627 / 0.0583 | 0.0627 / 0.0583 | 0.0581 | 0 | 374 | 2.05 |
| kurbo, demo's | 11113 | 0.982 | 0.0588 / 0.0576 | 0.0588 / 0.0576 | 0.0587 | 0 | 374 | 2.11 |
| direct plain | 8625 | 0.762 | 0.1923 / 0.1793 | 0.1923 / 0.1793 | 0.0680 | 2 | 374 | 2.00 |
| direct | 8933 | 0.790 | 0.1923 / 0.1793 | 0.1923 / 0.1793 | 0.0680 | 2 | 0 | 2.00 |
| direct 1/16 | 9220 | 0.815 | 0.1917 / 0.1787 | 0.1917 / 0.1787 | 0.0615 | 4 | 0 | 2.00 |
| direct, no check | 8439 | 0.746 | 2.6131 / 2.6131 | 2.6131 / 2.6131 | 0.3241 | 21 | 62 | 2.00 |
| direct, three | 8939 | 0.790 | 0.1923 / 0.1793 | 0.1923 / 0.1793 | 0.0680 | 1 | 0 | 2.00 |
| direct, by path | 8933 | 0.790 | 0.1923 / 0.1793 | 0.1923 / 0.1793 | 0.0680 | 2 | 0 | 2.00 |

- Held against 97225 true edge points a route (1951 more lie inside the stroke) and 83732 points under the pen.
- direct plain: 237 curves, 4031 steps, 225 halvings, 0 tight steps, 0 cusps; corners: 0 at the crossing, 7 straight, 13 through the point.
- direct: 237 curves, 4028 steps, 222 halvings, 139 tight steps, 0 cusps; corners: 0 at the crossing, 5 straight, 15 through the point.
- direct 1/16: 237 curves, 4168 steps, 223 halvings, 140 tight steps, 0 cusps; corners: 0 at the crossing, 5 straight, 15 through the point.
- direct, no check: 237 curves, 3806 steps, 0 halvings, 114 tight steps, 0 cusps; corners: 0 at the crossing, 5 straight, 15 through the point.
- direct, three: 237 curves, 4031 steps, 225 halvings, 139 tight steps, 0 cusps; corners: 0 at the crossing, 5 straight, 15 through the point.
- The path itself by R19b's flattening: 6168 edges, twice that 12336.
- Fewest edges beside the curves within 0.0686 px: 6974 with each side's steps its own, 7118 with steps shared (compare 2 x steps above).

### corpus-curved, 16 px a unit, 61 strokes

| route | edges | to kurbo | miss, px | any way | beyond, px | strokes over | holes | allocations a stroke |
|---|---|---|---|---|---|---|---|---|
| kurbo | 21279 | 1.000 | 0.0638 / 0.0622 | 0.0638 / 0.0622 | 0.0654 | 0 | 562 | 2.11 |
| kurbo, fit .003 | 19985 | 0.939 | 0.0653 / 0.0649 | 0.0653 / 0.0649 | 0.0651 | 0 | 562 | 2.16 |
| kurbo, fit .025 | 24909 | 1.171 | 0.0596 / 0.0652 | 0.0596 / 0.0652 | 0.0653 | 0 | 562 | 2.08 |
| kurbo, demo's | 21279 | 1.000 | 0.0638 / 0.0622 | 0.0638 / 0.0622 | 0.0654 | 0 | 562 | 2.11 |
| direct plain | 16477 | 0.774 | 0.7438 / 0.6923 | 0.7438 / 0.6923 | 0.0684 | 4 | 562 | 2.00 |
| direct | 17035 | 0.801 | 0.7438 / 0.6923 | 0.7438 / 0.6923 | 0.0684 | 4 | 0 | 2.00 |
| direct 1/16 | 17842 | 0.838 | 0.7428 / 0.6914 | 0.7428 / 0.6914 | 0.0619 | 4 | 0 | 2.00 |
| direct, no check | 16047 | 0.754 | 9.0104 / 9.0106 | 9.0104 / 9.0106 | 0.4685 | 21 | 82 | 2.00 |
| direct, three | 17047 | 0.801 | 0.7438 / 0.6923 | 0.7438 / 0.6923 | 0.0684 | 2 | 0 | 2.00 |
| direct, by path | 17035 | 0.801 | 0.7438 / 0.6923 | 0.7438 / 0.6923 | 0.0684 | 4 | 0 | 2.00 |

- Held against 192724 true edge points a route (3642 more lie inside the stroke) and 102182 points under the pen.
- direct plain: 237 curves, 7905 steps, 452 halvings, 0 tight steps, 0 cusps; corners: 0 at the crossing, 7 straight, 13 through the point.
- direct: 237 curves, 7902 steps, 449 halvings, 264 tight steps, 0 cusps; corners: 0 at the crossing, 5 straight, 15 through the point.
- direct 1/16: 237 curves, 8288 steps, 455 halvings, 277 tight steps, 0 cusps; corners: 0 at the crossing, 5 straight, 15 through the point.
- direct, no check: 237 curves, 7453 steps, 0 halvings, 219 tight steps, 0 cusps; corners: 0 at the crossing, 5 straight, 15 through the point.
- direct, three: 237 curves, 7908 steps, 455 halvings, 264 tight steps, 0 cusps; corners: 0 at the crossing, 5 straight, 15 through the point.
- The path itself by R19b's flattening: 12251 edges, twice that 24502.
- Fewest edges beside the curves within 0.0686 px: 13601 with each side's steps its own, 13884 with steps shared (compare 2 x steps above).

### corpus-straight, 1 px a unit, 83 strokes

| route | edges | to kurbo | miss, px | any way | beyond, px | strokes over | holes | allocations a stroke |
|---|---|---|---|---|---|---|---|---|
| kurbo | 1280 | 1.000 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 2.9987 | 0 | 0 | 2.00 |
| kurbo, fit .003 | 1280 | 1.000 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 2.9987 | 0 | 0 | 2.00 |
| kurbo, fit .025 | 1288 | 1.006 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 2.9987 | 0 | 0 | 2.00 |
| kurbo, demo's | 1280 | 1.000 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 2.9987 | 0 | 0 | 2.00 |
| direct plain | 1272 | 0.994 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 2.9987 | 0 | 0 | 2.00 |
| direct | 715 | 0.559 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 2.9987 | 0 | 0 | 2.00 |
| direct 1/16 | 717 | 0.560 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 2.9987 | 0 | 0 | 2.00 |
| direct, no check | 715 | 0.559 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 2.9987 | 0 | 0 | 2.00 |
| direct, three | 715 | 0.559 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 2.9987 | 0 | 0 | 2.00 |
| direct, by path | 715 | 0.559 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 2.9987 | 0 | 0 | 2.00 |

- Held against 3872 true edge points a route (394 more lie inside the stroke) and 9585 points under the pen.
- direct plain: 0 curves, 0 steps, 0 halvings, 0 tight steps, 0 cusps; corners: 0 at the crossing, 7 straight, 138 through the point.
- direct: 0 curves, 0 steps, 0 halvings, 0 tight steps, 0 cusps; corners: 143 at the crossing, 2 straight, 0 through the point.
- direct 1/16: 0 curves, 0 steps, 0 halvings, 0 tight steps, 0 cusps; corners: 143 at the crossing, 2 straight, 0 through the point.
- direct, no check: 0 curves, 0 steps, 0 halvings, 0 tight steps, 0 cusps; corners: 143 at the crossing, 2 straight, 0 through the point.
- direct, three: 0 curves, 0 steps, 0 halvings, 0 tight steps, 0 cusps; corners: 143 at the crossing, 2 straight, 0 through the point.
- The path itself by R19b's flattening: 210 edges, twice that 420.
- Fewest edges beside the curves within 0.0686 px: 0 with each side's steps its own, 0 with steps shared (compare 2 x steps above).

### corpus-straight, 4 px a unit, 83 strokes

| route | edges | to kurbo | miss, px | any way | beyond, px | strokes over | holes | allocations a stroke |
|---|---|---|---|---|---|---|---|---|
| kurbo | 1332 | 1.000 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 11.9947 | 0 | 0 | 2.00 |
| kurbo, fit .003 | 1328 | 0.997 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 11.9947 | 0 | 0 | 2.00 |
| kurbo, fit .025 | 1348 | 1.012 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 11.9947 | 0 | 0 | 2.00 |
| kurbo, demo's | 1332 | 1.000 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 11.9947 | 0 | 0 | 2.00 |
| direct plain | 1316 | 0.988 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 11.9947 | 0 | 0 | 2.00 |
| direct | 759 | 0.570 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 11.9947 | 0 | 0 | 2.00 |
| direct 1/16 | 765 | 0.574 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 11.9947 | 0 | 0 | 2.00 |
| direct, no check | 759 | 0.570 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 11.9947 | 0 | 0 | 2.00 |
| direct, three | 759 | 0.570 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 11.9947 | 0 | 0 | 2.00 |
| direct, by path | 759 | 0.570 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 11.9947 | 0 | 0 | 2.00 |

- Held against 3872 true edge points a route (394 more lie inside the stroke) and 13059 points under the pen.
- direct plain: 0 curves, 0 steps, 0 halvings, 0 tight steps, 0 cusps; corners: 0 at the crossing, 7 straight, 138 through the point.
- direct: 0 curves, 0 steps, 0 halvings, 0 tight steps, 0 cusps; corners: 143 at the crossing, 2 straight, 0 through the point.
- direct 1/16: 0 curves, 0 steps, 0 halvings, 0 tight steps, 0 cusps; corners: 143 at the crossing, 2 straight, 0 through the point.
- direct, no check: 0 curves, 0 steps, 0 halvings, 0 tight steps, 0 cusps; corners: 143 at the crossing, 2 straight, 0 through the point.
- direct, three: 0 curves, 0 steps, 0 halvings, 0 tight steps, 0 cusps; corners: 143 at the crossing, 2 straight, 0 through the point.
- The path itself by R19b's flattening: 210 edges, twice that 420.
- Fewest edges beside the curves within 0.0686 px: 0 with each side's steps its own, 0 with steps shared (compare 2 x steps above).

### corpus-straight, 16 px a unit, 83 strokes

| route | edges | to kurbo | miss, px | any way | beyond, px | strokes over | holes | allocations a stroke |
|---|---|---|---|---|---|---|---|---|
| kurbo | 1436 | 1.000 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 47.9788 | 0 | 0 | 2.00 |
| kurbo, fit .003 | 1428 | 0.994 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 47.9788 | 0 | 0 | 2.00 |
| kurbo, fit .025 | 1472 | 1.025 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 47.9788 | 0 | 0 | 2.00 |
| kurbo, demo's | 1436 | 1.000 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 47.9788 | 0 | 0 | 2.00 |
| direct plain | 1408 | 0.981 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 47.9788 | 0 | 0 | 2.00 |
| direct | 851 | 0.593 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 47.9788 | 0 | 0 | 2.00 |
| direct 1/16 | 861 | 0.600 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 47.9788 | 0 | 0 | 2.00 |
| direct, no check | 851 | 0.593 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 47.9788 | 0 | 0 | 2.00 |
| direct, three | 851 | 0.593 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 47.9788 | 0 | 0 | 2.00 |
| direct, by path | 851 | 0.593 | 0.0000 / 0.0000 | 0.0000 / 0.0000 | 47.9788 | 0 | 0 | 2.00 |

- Held against 3872 true edge points a route (394 more lie inside the stroke) and 14679 points under the pen.
- direct plain: 0 curves, 0 steps, 0 halvings, 0 tight steps, 0 cusps; corners: 0 at the crossing, 7 straight, 138 through the point.
- direct: 0 curves, 0 steps, 0 halvings, 0 tight steps, 0 cusps; corners: 143 at the crossing, 2 straight, 0 through the point.
- direct 1/16: 0 curves, 0 steps, 0 halvings, 0 tight steps, 0 cusps; corners: 143 at the crossing, 2 straight, 0 through the point.
- direct, no check: 0 curves, 0 steps, 0 halvings, 0 tight steps, 0 cusps; corners: 143 at the crossing, 2 straight, 0 through the point.
- direct, three: 0 curves, 0 steps, 0 halvings, 0 tight steps, 0 cusps; corners: 143 at the crossing, 2 straight, 0 through the point.
- The path itself by R19b's flattening: 210 edges, twice that 420.
- Fewest edges beside the curves within 0.0686 px: 0 with each side's steps its own, 0 with steps shared (compare 2 x steps above).
