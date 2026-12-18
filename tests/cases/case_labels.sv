module m;
  always_comb begin
    unique case (op)
      ALU_GE,   ALU_GEU,
      ALU_MAX,  ALU_MAXU: r = 1; // RV32B only
      ALU_LT,   ALU_LTU,
      ALU_MIN,  ALU_MINU, //RV32B only
      ALU_SLT,  ALU_SLTU: r = 0;

      ALU_A,

      ALU_B: r = 2;
      ALU_X: // why
        r = 3;
      default:;
    endcase
  end
endmodule
