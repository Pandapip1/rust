// The C `main` that rustc generates has no Rust instance: it carries the records of a typed
// compiler-introduced function, and its call into the Rust entry point carries that
// function's call-site frame, so an instance inlined into it keeps a context.

//@ compile-flags: -Copt-level=0 -Cdebuginfo=0

#![crate_type = "bin"]

// CHECK-LABEL: define{{.*}}i32 @main(
// CHECK: call {{.*}}!llvm.measurement ![[ORIGIN:[0-9]+]], !llvm.measurement.callsite ![[SITES:[0-9]+]]
// CHECK: ret i32 {{.*}}!llvm.measurement ![[ORIGIN]]
// CHECK-NEXT: {{^}$}}

// CHECK-DAG: ![[ORIGIN]] = !{![[RECORD:[0-9]+]]}
// CHECK-DAG: ![[RECORD]] = !{i128 [[ENTRY:-?[0-9]+]], i128 {{-?[0-9]+}}, ![[NONE:[0-9]+]], ![[ONCE:[0-9]+]]}
// CHECK-DAG: ![[NONE]] = !{}
// CHECK-DAG: ![[ONCE]] = !{![[NONE]]}
// CHECK-DAG: ![[SITES]] = !{![[SITE:[0-9]+]]}
// CHECK-DAG: ![[SITE]] = !{![[CONTEXT:[0-9]+]], ![[ONCE]]}
// CHECK-DAG: ![[CONTEXT]] = !{![[FRAME:[0-9]+]]}
// CHECK-DAG: ![[FRAME]] = !{i128 [[ENTRY]], i128 {{-?[0-9]+}}}

fn main() {}
