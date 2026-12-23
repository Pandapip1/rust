use std::cell::RefCell;

use rustc_proc_macro::bridge::client::Client;
use rustc_proc_macro::bridge::server::{MaybeCrossThread, MeasurementServer};
use rustc_proc_macro::measurement::CostKind;

use crate::measurement::InstructionCosts;

const BLOCK: u32 = 0;

struct BlockInputs<'a> {
    provider: &'a str,
    instructions: &'a [InstructionCosts],
    failure: RefCell<Option<String>>,
}

impl BlockInputs<'_> {
    fn instruction(&self, handle: u32) -> Result<&InstructionCosts, String> {
        handle
            .checked_sub(BLOCK + 1)
            .and_then(|index| self.instructions.get(index as usize))
            .ok_or_else(|| format!("expected an IR instruction handle, received {handle}"))
    }

    fn unavailable<T>(&self, api: &str) -> Result<T, String> {
        Err(format!("`{api}` is unavailable to a block_cost provider, which sees one block"))
    }
}

impl MeasurementServer for BlockInputs<'_> {
    fn report_failure(&self, operation: &str, message: Option<&str>) {
        let cause = message.unwrap_or("provider bridge panicked without a message");
        let provider = self.provider;
        self.failure
            .borrow_mut()
            .get_or_insert_with(|| format!("measurement provider {provider}: {operation}: {cause}"));
    }

    fn expansion_api(&self, api: String) -> Result<(), String> {
        Err(format!("`{api}` is an expansion API and is unavailable while measuring"))
    }

    fn ir_snapshots(&self, _region: u32) -> Result<Vec<u32>, String> {
        self.unavailable("IrRegion::snapshots")
    }

    fn ir_bitcode(&self, _snapshot: u32) -> Result<Vec<u8>, String> {
        self.unavailable("IrSnapshot::bitcode")
    }

    fn ir_module_identifier(&self, _snapshot: u32) -> Result<Vec<u8>, String> {
        self.unavailable("IrSnapshot::module_identifier")
    }

    fn ir_functions(&self, _snapshot: u32) -> Result<Vec<u32>, String> {
        self.unavailable("IrSnapshot::functions")
    }

    fn ir_function_symbol(&self, _function: u32) -> Result<Vec<u8>, String> {
        self.unavailable("IrFunction::symbol")
    }

    fn ir_function_module_index(&self, _function: u32) -> Result<usize, String> {
        self.unavailable("IrFunction::module_index")
    }

    fn ir_blocks(&self, _function: u32) -> Result<Vec<u32>, String> {
        self.unavailable("IrFunction::blocks")
    }

    fn ir_instructions(&self, block: u32) -> Result<Vec<u32>, String> {
        if block != BLOCK {
            return Err(format!("expected the IR block handle, received {block}"));
        }
        let count = u32::try_from(self.instructions.len())
            .map_err(|_| format!("{} instructions exceed the bridge handle range", self.instructions.len()))?;
        Ok((BLOCK + 1..=BLOCK + count).collect())
    }

    fn ir_cost(&self, instruction: u32, kind: CostKind) -> Result<Option<(i64, u64)>, String> {
        let costs = self.instruction(instruction)?;
        let index = match kind {
            CostKind::ReciprocalThroughput => 0,
            CostKind::Latency => 1,
            CostKind::CodeSize => 2,
            CostKind::SizeAndLatency => 3,
        };
        Ok(costs.numerators[index].map(|value| (value, costs.denominator.get())))
    }
}

pub struct BlockCostRun {
    pub cross_thread: bool,
    pub backtrace: bool,
}

impl BlockCostRun {
    pub fn cost(
        &self,
        client: &Client,
        provider: &str,
        instructions: &[InstructionCosts],
    ) -> Result<u64, String> {
        let inputs = BlockInputs { provider, instructions, failure: RefCell::new(None) };
        let strategy = MaybeCrossThread { cross_thread: self.cross_thread };
        let result = client.measure_block(&strategy, &inputs, BLOCK, self.backtrace);
        if let Some(failure) = inputs.failure.into_inner() {
            return Err(failure);
        }
        match result {
            Ok(Ok(cost)) => Ok(cost),
            Ok(Err(())) => Err(format!("measurement bridge failed for {provider} without a diagnostic")),
            Err(panic) => Err(match panic.into_string() {
                Some(cause) => format!("measurement provider {provider} panicked: {cause}"),
                None => format!("measurement provider {provider} panicked without a message"),
            }),
        }
    }
}
