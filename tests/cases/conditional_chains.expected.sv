module m;
  assign y        = a ? b : c ? d : e;
  assign result_o = sel_add_i ? operand_a_i + operand_b_i
                    : sel_sub_i ? operand_a_i - operand_b_i
                    : sel_xor_i ? operand_a_i ^ operand_b_i
                    : '0;
  assign z        =
      enable ? operand_a_i + operand_b_i + operand_c_i + operand_d_i : operand_e_i + operand_f_i;
endmodule
