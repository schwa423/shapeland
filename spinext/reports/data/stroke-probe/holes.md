## P4: holes

Areas over h^2. `predicted` is a model with exact offset curves; `through centre` is the
prototype's tight rule, `reversed` the prototype with kurbo's inner side.

| case | kurbo | reversed | through centre | predicted for kurbo |
|---|---|---|---|---|
| circle, r = 1, width 6 | 1.391 | 1.392 | 0.000 | 1.40 (4 pi / 9) |
| circle, r = 1, width 1 | 0.000 | 0.000 | 0.000 | 0 |
| parabola to its tip, h = 2 | 0.166 | 0.166 | 0.000 | 0.18 |
| parabola through its tip, h = 2 | 0.000 | 0.000 | 0.000 | 0 |
| parabola to its tip, then a line, h = 2 | 0.061 | 0.061 | 0.000 | 0.06, corrected |

- circle, r = 1, width 6: the prediction for kurbo HOLDS; through the centre points leaves none
- circle, r = 1, width 1: the prediction for kurbo HOLDS; through the centre points leaves none
- parabola to its tip, h = 2: the prediction for kurbo HOLDS; through the centre points leaves none
- parabola through its tip, h = 2: the prediction for kurbo HOLDS; through the centre points leaves none
- parabola to its tip, then a line, h = 2: the prediction for kurbo HOLDS; through the centre points leaves none

