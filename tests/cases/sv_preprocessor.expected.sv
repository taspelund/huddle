`timescale 1ns/1ps
`include "defs.svh"
`define WIDTH 8
`define MAX(a, b) ((a) > (b) ? (a) : (b))
`define REG(name, w) \
  logic [w-1:0] name; \
  always_ff @(posedge clk) name <= name``_d;
`ifndef SYNTHESIS
`define ASSERT_ON
`endif

module pre;
  logic [`WIDTH-1:0] a;
  `REG(count, 4)
  `ifdef ASSERT_ON
  initial $display("asserts on");
  `elsif FAST
  initial $display("fast");
  `else
  initial $display("none");
  `endif
  assign m = `MAX(a, b);
  always_comb begin
    `ifdef DEBUG
    x = 1;
    `endif
    y = `WIDTH'd3;
  end
  initial $display("%s:%0d", `__FILE__, `__LINE__);
endmodule
`undef WIDTH
`resetall
