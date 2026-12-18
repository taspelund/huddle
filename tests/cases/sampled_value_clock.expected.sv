module m;
  assert property (
    @(posedge clk)
    $changed(ping_skew_i, @clk_i) |-> $past(a, 1, en, @(posedge clk))
  );
endmodule
