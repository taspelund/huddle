module m;
  always @(negedge cnt or posedge b
      or negedge ready or posedge data
      or negedge state) y <= a;
  always @(posedge clk_i,
      negedge rst_ni,
      posedge other_reset_signal)
    y <= a;
endmodule
