module m;
  initial begin
    `DV_CHECK_RANDOMIZE_WITH_FATAL(pop_stack_instr[num_of_reg_to_save],
                                   rd == cfg.sp; rs1 == cfg.sp; imm == stack_len;)
    x  =  1;
    `DV_SPINWAIT(wait (integ_fail == 1);, , , "Wait for integrity error timeout");
    `DV_SPINWAIT_EXIT(
        // TODO: this may be needed in future
        repeat (req.device_delay) @(`CB);
        `CB.ready_int <= 1'b1;
        @(`CB);
        `CB.ready_int <= 1'b0;,
        wait (cfg.in_reset))
    `debug($display("ST_RD:  %2d 0x%08x", latched_rd, latched_stalu ? alu_out_q : reg_out);)
    `DV_CHECK_RANDOMIZE_WITH_FATAL(jump[i],
      if (has_rd) {
        rd dist {RA := 5, T1 := 2, [SP:T0] :/ 1, [T2:T6] :/ 2};
        rd != rs1;
      })
    `uvm_info(`gfn, $sformatf("x %0d", y), UVM_LOW)
  end
endmodule
class c;
  `R_INSTR_CG_BEGIN(xor)
    cp_logical   : coverpoint instr.logical_similarity;
  `CG_END
  `INSTR_CG_BEGIN(c_slli)
    `DV(cp_gpr_hazard  : coverpoint instr.gpr_hazard {
      bins valid_hazard[] = {NO_HAZARD, RAW_HAZARD};
    })
  `CG_END
endclass
