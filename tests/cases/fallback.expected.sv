module fb;
  logic a;
  assert property (@(posedge clk) a |->
                   ##1 b);
  covergroup cg @(posedge clk);
    coverpoint a;
  endgroup
  assign b = a;
endmodule
