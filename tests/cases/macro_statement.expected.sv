module m;
  initial begin
    `ASSERT(
      SetNeverTrue_A, set_i !== 1'b1
    )
    /* c */
  end
  initial begin
    `uvm_info(
      `gfn,
      $sformatf("seed 0x%08h", seed),
      UVM_LOW
    )
  end
  initial
    case (a)
      1: `foo(aaaaaaaa, bbbbbbbbbb)
    endcase
endmodule
