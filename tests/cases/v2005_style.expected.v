// SystemVerilog words are ordinary identifiers in Verilog-2005 files.
module v2005 (clk, rst, logic, bit, q);
  input            clk, rst;
  input      [7:0] logic;
  input            bit;
  output reg [7:0] q;
  integer   i;
  reg [7:0] mem [0:15];
  wire      int = logic[0];
  parameter  WIDTH = 8;
  localparam DEPTH = 1 << 4;
  defparam u_sub.P = 2;
  always @(posedge clk or posedge rst)
    if (rst) q <= 0;
    else begin
      for (i = 0; i < 16; i = i + 1) mem[i] <= 0;
      q <= logic;
    end
  generate
    genvar g;
    for (g = 0; g < 2; g = g + 1) begin : blk
      sub u_sub (
        .a(logic[g])
      );
    end
  endgenerate
  function [7:0] inc;
    input [7:0] x;
    inc = x + 1;
  endfunction
endmodule
