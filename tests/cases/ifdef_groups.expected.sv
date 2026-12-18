module m;
  always @(posedge clk) begin
    if (resetn && x)
`ifdef A
      a <= 1;
`elsif B
      b <= 1;
`else
      c <= 1;
    `endif
    d <= 2;
    `ifdef C
    e <= 3;
    `else
    e <= 4;
    `endif
  end
endmodule
