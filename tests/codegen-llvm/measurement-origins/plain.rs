// Every instruction of a function carries its origin: one record of the function's own
// region, with no call-site context and one point without loop axes. The records do not
// depend on debug info.

//@ revisions: debug nodebug
//@ compile-flags: -Copt-level=0 -Coverflow-checks=off
//@[debug] compile-flags: -Cdebuginfo=2
//@[nodebug] compile-flags: -Cdebuginfo=0

#![crate_type = "lib"]

// CHECK-LABEL: define{{.*}}i32 @plain(
// CHECK-NOT: {{^  [^ !][^!]*[^![]$}}
// CHECK: mul i32 %a, %b{{.*}}!llvm.measurement ![[ORIGIN:[0-9]+]]
// CHECK-NOT: {{^  [^ !][^!]*[^![]$}}
// CHECK: ret i32 {{.*}}!llvm.measurement ![[ORIGIN]]
// CHECK-NEXT: {{^}$}}
#[no_mangle]
pub fn plain(a: u32, b: u32) -> u32 {
    (a * b) ^ 3
}

// CHECK-DAG: ![[ORIGIN]] = !{![[RECORD:[0-9]+]]}
// CHECK-DAG: ![[RECORD]] = !{i128 {{-?[0-9]+}}, i128 {{-?[0-9]+}}, ![[NONE:[0-9]+]], ![[ONCE:[0-9]+]]}
// CHECK-DAG: ![[NONE]] = !{}
// CHECK-DAG: ![[ONCE]] = !{![[NONE]]}
