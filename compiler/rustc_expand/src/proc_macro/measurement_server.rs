use std::cell::{Cell, RefCell};
use std::ops::Range;

use rustc_data_structures::fx::FxIndexSet;
use rustc_errors::ErrorGuaranteed;
use rustc_middle::middle::measurement::Snapshot;
use rustc_middle::ty::TyCtxt;
use rustc_proc_macro::bridge::server::MeasurementServer;
use rustc_proc_macro::measurement::CostKind;
use rustc_span::Span;

pub struct ObjectCopy<'a> {
    pub object: &'a [u8],
    pub blocks: Vec<Range<usize>>,
}

pub enum RegionInput<'a> {
    Machine(Vec<ObjectCopy<'a>>),
    Ir(Vec<&'a Snapshot>),
}

#[derive(Clone, Copy, Eq, PartialEq, Hash, Debug)]
enum Handle {
    Region,
    Copy(usize),
    ObjectBlock(usize, usize),
    Snapshot(usize),
    Function(usize, usize),
    IrBlock(usize, usize, usize),
    Instruction(usize, usize, usize, usize),
}

pub struct Inputs<'a, 'tcx> {
    tcx: TyCtxt<'tcx>,
    span: Span,
    region: RegionInput<'a>,
    handles: RefCell<FxIndexSet<Handle>>,
    failure: Cell<Option<ErrorGuaranteed>>,
}

impl<'a, 'tcx> Inputs<'a, 'tcx> {
    pub fn new(tcx: TyCtxt<'tcx>, span: Span, region: RegionInput<'a>) -> Self {
        let mut handles = FxIndexSet::default();
        handles.insert(Handle::Region);
        Self { tcx, span, region, handles: RefCell::new(handles), failure: Cell::new(None) }
    }

    pub fn root(&self) -> u32 { 0 }

    pub fn failure(&self) -> Option<ErrorGuaranteed> { self.failure.get() }

    fn get(&self, id: u32) -> Result<Handle, String> {
        self.handles.borrow().get_index(id as usize).copied()
            .ok_or_else(|| format!("unknown measurement handle {id}"))
    }

    fn children(&self, count: usize, child: impl Fn(usize) -> Handle) -> Result<Vec<u32>, String> {
        let mut handles = self.handles.borrow_mut();
        (0..count).map(|i| {
            let (index, _) = handles.insert_full(child(i));
            u32::try_from(index).map_err(|_| format!("handle index {index} exceeds the compiler bridge range"))
        }).collect()
    }

    fn root_handle(&self, id: u32) -> Result<(), String> {
        if self.get(id)? == Handle::Region { Ok(()) } else { Err(format!("expected a region handle, received {id}")) }
    }

    fn copies(&self) -> Result<&[ObjectCopy<'a>], String> {
        match &self.region {
            RegionInput::Machine(copies) => Ok(copies),
            RegionInput::Ir(_) => Err("expected a native object region".into()),
        }
    }

    fn snapshots(&self) -> Result<&[&'a Snapshot], String> {
        match &self.region {
            RegionInput::Ir(snapshots) => Ok(snapshots),
            RegionInput::Machine(_) => Err("expected an IR region".into()),
        }
    }
}

impl MeasurementServer for Inputs<'_, '_> {
    fn report_failure(&self, operation: &str, message: Option<&str>) {
        let cause = message.unwrap_or("provider bridge panicked without a message");
        let error = self.tcx.dcx().span_err(self.span, format!("measurement {operation}: {cause}"));
        self.failure.set(Some(error));
    }

    fn object_copies(&self, region: u32) -> Result<Vec<u32>, String> {
        self.root_handle(region)?;
        self.children(self.copies()?.len(), Handle::Copy)
    }

    fn object_blocks(&self, copy: u32) -> Result<Vec<u32>, String> {
        let Handle::Copy(c) = self.get(copy)? else { return Err(format!("expected a native copy handle, received {copy}")); };
        self.children(self.copies()?[c].blocks.len(), |b| Handle::ObjectBlock(c, b))
    }

    fn object_block_bytes(&self, block: u32) -> Result<Vec<u8>, String> {
        let Handle::ObjectBlock(c, b) = self.get(block)? else { return Err(format!("expected a native block handle, received {block}")); };
        let copy = &self.copies()?[c];
        let range = &copy.blocks[b];
        copy.object.get(range.clone()).map(<[u8]>::to_vec)
            .ok_or_else(|| format!("object block range {range:?} exceeds the {}-byte emitted object", copy.object.len()))
    }

    fn ir_snapshots(&self, region: u32) -> Result<Vec<u32>, String> {
        self.root_handle(region)?;
        self.children(self.snapshots()?.len(), Handle::Snapshot)
    }

    fn ir_bitcode(&self, snapshot: u32) -> Result<Vec<u8>, String> {
        let Handle::Snapshot(s) = self.get(snapshot)? else { return Err(format!("expected an IR snapshot handle, received {snapshot}")); };
        Ok(self.snapshots()?[s].bitcode.clone())
    }

    fn ir_module_identifier(&self, snapshot: u32) -> Result<Vec<u8>, String> {
        let Handle::Snapshot(s) = self.get(snapshot)? else { return Err(format!("expected an IR snapshot handle, received {snapshot}")); };
        Ok(self.snapshots()?[s].module_identifier.clone())
    }

    fn ir_function_symbol(&self, function: u32) -> Result<Vec<u8>, String> {
        let Handle::Function(s, f) = self.get(function)? else { return Err(format!("expected an IR function handle, received {function}")); };
        Ok(self.snapshots()?[s].functions[f].symbol.clone())
    }

    fn ir_function_module_index(&self, function: u32) -> Result<usize, String> {
        let Handle::Function(s, f) = self.get(function)? else { return Err(format!("expected an IR function handle, received {function}")); };
        Ok(self.snapshots()?[s].functions[f].module_index)
    }

    fn ir_functions(&self, snapshot: u32) -> Result<Vec<u32>, String> {
        let Handle::Snapshot(s) = self.get(snapshot)? else { return Err(format!("expected an IR snapshot handle, received {snapshot}")); };
        self.children(self.snapshots()?[s].functions.len(), |f| Handle::Function(s, f))
    }

    fn ir_blocks(&self, function: u32) -> Result<Vec<u32>, String> {
        let Handle::Function(s, f) = self.get(function)? else { return Err(format!("expected an IR function handle, received {function}")); };
        self.children(self.snapshots()?[s].functions[f].blocks.len(), |b| Handle::IrBlock(s, f, b))
    }

    fn ir_instructions(&self, block: u32) -> Result<Vec<u32>, String> {
        let Handle::IrBlock(s, f, b) = self.get(block)? else { return Err(format!("expected an IR block handle, received {block}")); };
        self.children(self.snapshots()?[s].functions[f].blocks[b].len(), |i| Handle::Instruction(s, f, b, i))
    }

    fn ir_cost(&self, instruction: u32, kind: CostKind) -> Result<Option<(i64, u64)>, String> {
        let Handle::Instruction(s, f, b, i) = self.get(instruction)? else { return Err(format!("expected an IR instruction handle, received {instruction}")); };
        let costs = &self.snapshots()?[s].functions[f].blocks[b][i];
        let index = match kind {
            CostKind::ReciprocalThroughput => 0,
            CostKind::Latency => 1,
            CostKind::CodeSize => 2,
            CostKind::SizeAndLatency => 3,
        };
        Ok(costs.numerators[index].map(|value| (value, costs.denominator.get())))
    }
}
