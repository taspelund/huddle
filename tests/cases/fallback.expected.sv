module fb;
  logic a;
  assert property (@(posedge clk) a |->
                   ##1 b);
  covergroup cg @(posedge clk);
    coverpoint a;
  endgroup
  assign b = a;
  `KEEP reg [3:0] kept;
  initial begin
    `uvm_info("fb", "start", UVM_LOW)
    q.sort() with (item.x);
  end
endmodule
