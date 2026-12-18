module m;
  initial begin
    `ASSERT(
      SetNeverTrue_A, set_i !== 1'b1
    )
    /* c */
  end
endmodule
