module m;
  initial
    case (x)
      A      : y = 1;
      `VECTOR_INCLUDE( "riscv_instr_cover_group_inc_cg_sample.sv" )
      default: y = 0;
    endcase
endmodule
