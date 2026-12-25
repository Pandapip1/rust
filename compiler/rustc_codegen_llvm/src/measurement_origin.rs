use rustc_codegen_ssa::traits::{
    BaseTypeCodegenMethods, ConstCodegenMethods, MeasurementAxis, MeasurementBuilderMethods,
    MeasurementCodegenMethods, MeasurementFrame, MeasurementIndex, MeasurementRecord,
};
use rustc_middle::bug;

use crate::builder::Builder;
use crate::context::CodegenCx;
use crate::llvm::{self, BasicBlock, Metadata, Value};

impl<'ll, 'tcx> CodegenCx<'ll, 'tcx> {
    fn measurement_tuple(&self, operands: &[&'ll Metadata]) -> &'ll Metadata {
        unsafe { llvm::LLVMMDNodeInContext2(self.llcx, operands.as_ptr(), operands.len()) }
    }

    fn measurement_id(&self, id: u128) -> &'ll Metadata {
        llvm::LLVMValueAsMetadata(self.const_uint_big(self.type_i128(), id))
    }

    fn measurement_context(&self, context: &[MeasurementFrame]) -> &'ll Metadata {
        let frames: Vec<_> = context
            .iter()
            .map(|frame| {
                self.measurement_tuple(&[
                    self.measurement_id(frame.instance),
                    self.measurement_id(frame.site),
                ])
            })
            .collect();
        self.measurement_tuple(&frames)
    }

    fn measurement_iterations(&self, point: &[MeasurementAxis<&'ll Metadata>]) -> &'ll Metadata {
        let axes: Vec<_> = point
            .iter()
            .map(|axis| {
                let index = match axis.index {
                    MeasurementIndex::Ordinal(ordinal) => ordinal,
                    MeasurementIndex::Natural(n) => unsafe {
                        llvm::LLVMRustMeasurementNatural(self.llcx, n)
                    },
                };
                self.measurement_tuple(&[self.measurement_id(axis.region), index])
            })
            .collect();
        let point = self.measurement_tuple(&axes);
        self.measurement_tuple(&[point])
    }
}

impl<'ll, 'tcx> MeasurementCodegenMethods for CodegenCx<'ll, 'tcx> {
    fn measurement_ordinal(&self) -> &'ll Metadata {
        unsafe { llvm::LLVMRustMeasurementOrdinal(self.llcx) }
    }

    fn measurement_records(&self, records: &[MeasurementRecord<'_, &'ll Metadata>]) -> &'ll Metadata {
        let records: Vec<_> = records
            .iter()
            .map(|record| {
                self.measurement_tuple(&[
                    self.measurement_id(record.instance),
                    self.measurement_id(record.region),
                    self.measurement_context(record.context),
                    self.measurement_iterations(record.point),
                ])
            })
            .collect();
        self.measurement_tuple(&records)
    }

    fn measurement_call_site(
        &self,
        context: &[MeasurementFrame],
        point: &[MeasurementAxis<&'ll Metadata>],
    ) -> &'ll Metadata {
        let site = self.measurement_tuple(&[
            self.measurement_context(context),
            self.measurement_iterations(point),
        ]);
        self.measurement_tuple(&[site])
    }

    fn set_entry_measurement_origin(&self, records: Option<&'ll Metadata>) {
        self.measurement_entry.set(records);
    }

    fn bind_measurement_loops(
        &self,
        llfn: &'ll Value,
        loops: &[(&'ll BasicBlock, u128, &'ll Metadata)],
    ) {
        let headers: Vec<_> = loops.iter().map(|&(header, _, _)| header).collect();
        let regions: Vec<u64> = loops
            .iter()
            .flat_map(|&(_, region, _)| [region as u64, (region >> 64) as u64])
            .collect();
        let ordinals: Vec<_> = loops.iter().map(|&(_, _, ordinal)| ordinal).collect();
        let status = unsafe {
            llvm::LLVMRustBindMeasurementLoops(
                llfn,
                headers.as_ptr(),
                regions.as_ptr(),
                ordinals.as_ptr(),
                loops.len(),
            )
        };
        if status.into_result().is_err() {
            bug!(
                "binding measurement loops: {}",
                llvm::last_error().unwrap_or_else(|| "LLVM returned failure without a message".into())
            );
        }
    }
}

impl<'ll, 'tcx> MeasurementBuilderMethods for Builder<'_, 'll, 'tcx> {
    fn set_measurement_origin(&mut self, records: &'ll Metadata, call_sites: Option<&'ll Metadata>) {
        unsafe { llvm::LLVMRustSetMeasurementOrigin(self.llbuilder, Some(records), call_sites) }
    }
}
