// An instruction inside two loops carries the records of the function and of both loops,
// outermost first, each with the same point: one axis per enclosing loop, outermost first,
// indexed by the ordinal of that physical loop. The latches of each loop bind its ordinal.

//@ revisions: every shape
//@ compile-flags: -Copt-level=0 -Coverflow-checks=off -Cdebuginfo=0

#![crate_type = "lib"]

// every-LABEL: define{{.*}}i32 @nested(
// every-NOT: {{^  [^ !][^!]*[^![]$}}
// every: {{^}$}}

// shape-LABEL: define{{.*}}i32 @nested(
// shape-DAG: mul i32 {{.*}}!llvm.measurement ![[INNER:[0-9]+]]
// shape-DAG: ![[INNER]] = !{![[FN:[0-9]+]], ![[OUTER:[0-9]+]], ![[INNERMOST:[0-9]+]]}
// shape-DAG: ![[FN]] = !{i128 [[INSTANCE:-?[0-9]+]], i128 {{-?[0-9]+}}, ![[NONE:[0-9]+]], ![[POINTS:[0-9]+]]}
// shape-DAG: ![[OUTER]] = !{i128 [[INSTANCE]], i128 [[OUTER_REGION:-?[0-9]+]], ![[NONE]], ![[POINTS]]}
// shape-DAG: ![[INNERMOST]] = !{i128 [[INSTANCE]], i128 [[INNER_REGION:-?[0-9]+]], ![[NONE]], ![[POINTS]]}
// shape-DAG: ![[NONE]] = !{}
// shape-DAG: ![[POINTS]] = !{![[POINT:[0-9]+]]}
// shape-DAG: ![[POINT]] = !{![[OUTER_AXIS:[0-9]+]], ![[INNER_AXIS:[0-9]+]]}
// shape-DAG: ![[OUTER_AXIS]] = !{i128 [[OUTER_REGION]], ![[OUTER_ORDINAL:[0-9]+]]}
// shape-DAG: ![[INNER_AXIS]] = !{i128 [[INNER_REGION]], ![[INNER_ORDINAL:[0-9]+]]}
// shape-DAG: ![[OUTER_ORDINAL]] = distinct !{i8 0}
// shape-DAG: ![[INNER_ORDINAL]] = distinct !{i8 0}
// shape-DAG: ![[OUTER_LOOP:[0-9]+]] = distinct !{![[OUTER_LOOP]], ![[OUTER_OPTION:[0-9]+]]}
// shape-DAG: ![[OUTER_OPTION]] = !{!"llvm.loop.measurement", i128 [[OUTER_REGION]], ![[OUTER_ORDINAL]]}
// shape-DAG: ![[INNER_LOOP:[0-9]+]] = distinct !{![[INNER_LOOP]], ![[INNER_OPTION:[0-9]+]]}
// shape-DAG: ![[INNER_OPTION]] = !{!"llvm.loop.measurement", i128 [[INNER_REGION]], ![[INNER_ORDINAL]]}
// shape-DAG: br label %{{.*}}!llvm.loop ![[OUTER_LOOP]],
// shape-DAG: br label %{{.*}}!llvm.loop ![[INNER_LOOP]],
#[no_mangle]
pub fn nested(n: u32, m: u32) -> u32 {
    let mut s = 0;
    let mut i = 0;
    while i < n {
        let mut j = 0;
        while j < m {
            s ^= i * j;
            j += 1;
        }
        i += 1;
    }
    s
}
