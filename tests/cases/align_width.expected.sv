module m;
  always @* begin
    case (1'b1)
      instr_beq: alu_out_0 = alu_eq;
      instr_bne: alu_out_0 = !alu_eq;
      instr_xori || instr_xor: alu_out = reg_op1 ^ reg_op2;
      BARREL_SHIFTER
          && (instr_srl || instr_srli || instr_sra
              || instr_srai): alu_out = alu_shr;
    endcase
  end
endmodule
