// After LLVM fully unrolls a loop, each copy of its body keeps its source iteration: the
// loop's axis is indexed by the natural number of that iteration.

//@ compile-flags: -Copt-level=3 -Cdebuginfo=0 -Ccodegen-units=1

#![crate_type = "lib"]

// CHECK-LABEL: define{{.*}}i32 @unrolled(
// CHECK-NOT: br {{.*}}!llvm.loop
// CHECK: ret i32
#[no_mangle]
pub fn unrolled(xs: &[u32; 4]) -> u32 {
    let mut s = 1u32;
    let mut i = 0;
    while i < 4 {
        s = s.wrapping_mul(31) ^ xs[i];
        i += 1;
    }
    s
}

// CHECK-DAG: ![[ZERO:[0-9]+]] = !{i8 1, i32 0}
// CHECK-DAG: ![[ONE:[0-9]+]] = !{i8 1, i32 1}
// CHECK-DAG: ![[TWO:[0-9]+]] = !{i8 1, i32 2}
// CHECK-DAG: ![[THREE:[0-9]+]] = !{i8 1, i32 3}
// CHECK-DAG: !{i128 [[LOOP:-?[0-9]+]], ![[ZERO]]}
// CHECK-DAG: !{i128 [[LOOP]], ![[ONE]]}
// CHECK-DAG: !{i128 [[LOOP]], ![[TWO]]}
// CHECK-DAG: !{i128 [[LOOP]], ![[THREE]]}
