// A loop whose latch is a switch and a loop whose latch is an invoke both bind their
// ordinal on that latch, and the instructions of the cleanup path carry origins too.

//@ compile-flags: -Copt-level=0 -Coverflow-checks=off -Cdebuginfo=0 -Cpanic=unwind
//@ needs-unwind

#![crate_type = "lib"]

pub struct Guard(u32);

impl Drop for Guard {
    fn drop(&mut self) {
        unsafe { side(self.0) }
    }
}

unsafe extern "Rust" {
    safe fn side(x: u32);
}

// CHECK-LABEL: define{{.*}}i32 @switch_latch(
// CHECK: switch i8 {{.*}} [
// CHECK: ], !llvm.loop ![[SWITCH_LOOP:[0-9]+]], !llvm.measurement
#[no_mangle]
pub fn switch_latch(xs: &[u8]) -> u32 {
    let mut s = 0;
    let mut i = 0;
    loop {
        i += 1;
        match xs[i] {
            0 => break,
            1 => continue,
            _ => s += 1,
        }
        s += 2;
    }
    s
}

// CHECK-LABEL: define{{.*}}void @invoke_latch(
// CHECK: invoke void @side(i32 0)
// CHECK-NEXT: to label %{{.*}} unwind label %{{.*}}, !llvm.loop ![[INVOKE_LOOP:[0-9]+]], !llvm.measurement
// CHECK: landingpad
// CHECK-NEXT: cleanup{{.*}}!llvm.measurement
#[no_mangle]
pub fn invoke_latch() {
    let _guard = Guard(1);
    loop {
        side(0);
    }
}

// CHECK-DAG: ![[SWITCH_LOOP]] = distinct !{![[SWITCH_LOOP]], ![[SWITCH_OPTION:[0-9]+]]}
// CHECK-DAG: ![[SWITCH_OPTION]] = !{!"llvm.loop.measurement", i128 {{-?[0-9]+}}, ![[SWITCH_ORDINAL:[0-9]+]]}
// CHECK-DAG: ![[SWITCH_ORDINAL]] = distinct !{i8 0}
// CHECK-DAG: ![[INVOKE_LOOP]] = distinct !{![[INVOKE_LOOP]], ![[INVOKE_OPTION:[0-9]+]]}
// CHECK-DAG: ![[INVOKE_OPTION]] = !{!"llvm.loop.measurement", i128 {{-?[0-9]+}}, ![[INVOKE_ORDINAL:[0-9]+]]}
// CHECK-DAG: ![[INVOKE_ORDINAL]] = distinct !{i8 0}
