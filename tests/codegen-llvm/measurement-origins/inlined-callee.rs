// A callee inlined in MIR keeps its own records under the caller's call-site frame, and
// the caller's records and loop axes stay on every inlined instruction. A call inside the
// inlined callee keeps the call-site identity it has in the callee's own copy, under the
// caller's frame.

//@ compile-flags: -Copt-level=0 -Coverflow-checks=off -Cdebuginfo=0 -Zinline-mir=yes
//@ compile-flags: -Ccodegen-units=1

#![crate_type = "lib"]

// CHECK-LABEL: define{{.*}}i32 @leaf(
#[inline(never)]
#[no_mangle]
pub fn leaf(x: u32) -> u32 {
    x ^ 5
}

// CHECK-LABEL: define{{.*}}i32 @{{.*}}6middle{{.*}}(
// CHECK: call i32 @leaf({{.*}}!llvm.measurement.callsite ![[MIDDLE_SITES:[0-9]+]]
#[inline(always)]
pub fn middle(x: u32) -> u32 {
    leaf(x) * 7
}

pub static MIDDLE: fn(u32) -> u32 = middle;

// CHECK-LABEL: define{{.*}}i32 @outer(
// CHECK: call i32 @leaf({{.*}}!llvm.measurement.callsite ![[OUTER_SITES:[0-9]+]]
// CHECK: mul i32 {{.*}}, 7{{.*}}!llvm.measurement ![[INLINED:[0-9]+]]
#[no_mangle]
pub fn outer(n: u32) -> u32 {
    let mut s = 0;
    let mut i = 0;
    while i < n {
        s ^= middle(i);
        i += 1;
    }
    s
}

// CHECK-DAG: ![[MIDDLE_SITES]] = !{![[MIDDLE_SITE:[0-9]+]]}
// CHECK-DAG: ![[MIDDLE_SITE]] = !{![[MIDDLE_CONTEXT:[0-9]+]], ![[ONCE:[0-9]+]]}
// CHECK-DAG: ![[MIDDLE_CONTEXT]] = !{![[LEAF_FRAME:[0-9]+]]}
// CHECK-DAG: ![[LEAF_FRAME]] = !{i128 [[MIDDLE:-?[0-9]+]], i128 {{-?[0-9]+}}}
// CHECK-DAG: ![[ONCE]] = !{![[NONE:[0-9]+]]}
// CHECK-DAG: ![[NONE]] = !{}
// CHECK-DAG: ![[OUTER_SITES]] = !{![[OUTER_SITE:[0-9]+]]}
// CHECK-DAG: ![[OUTER_SITE]] = !{![[OUTER_CONTEXT:[0-9]+]], ![[LOOP_POINTS:[0-9]+]]}
// CHECK-DAG: ![[OUTER_CONTEXT]] = !{![[MIDDLE_FRAME:[0-9]+]], ![[LEAF_FRAME]]}
// CHECK-DAG: ![[MIDDLE_FRAME]] = !{i128 [[OUTER:-?[0-9]+]], i128 {{-?[0-9]+}}}
// CHECK-DAG: ![[INLINED]] = !{![[OUTER_FN:[0-9]+]], ![[OUTER_LOOP:[0-9]+]], ![[MIDDLE_FN:[0-9]+]]}
// CHECK-DAG: ![[OUTER_FN]] = !{i128 [[OUTER]], i128 {{-?[0-9]+}}, ![[NONE]], ![[LOOP_POINTS]]}
// CHECK-DAG: ![[OUTER_LOOP]] = !{i128 [[OUTER]], i128 [[LOOP_REGION:-?[0-9]+]], ![[NONE]], ![[LOOP_POINTS]]}
// CHECK-DAG: ![[MIDDLE_FN]] = !{i128 [[MIDDLE]], i128 {{-?[0-9]+}}, ![[MIDDLE_IN_LOOP:[0-9]+]], ![[LOOP_POINTS]]}
// CHECK-DAG: ![[MIDDLE_IN_LOOP]] = !{![[MIDDLE_FRAME]]}
// CHECK-DAG: ![[LOOP_POINTS]] = !{![[LOOP_POINT:[0-9]+]]}
// CHECK-DAG: ![[LOOP_POINT]] = !{![[LOOP_AXIS:[0-9]+]]}
// CHECK-DAG: ![[LOOP_AXIS]] = !{i128 [[LOOP_REGION]], ![[LOOP_ORDINAL:[0-9]+]]}
// CHECK-DAG: ![[LOOP_ORDINAL]] = distinct !{i8 0}
