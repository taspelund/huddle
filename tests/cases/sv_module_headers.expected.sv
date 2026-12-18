module empty_ports ();
endmodule

module no_ports;
endmodule : no_ports

module params #(
  parameter  int WIDTH = 8,
  parameter      DEPTH = 16,
  localparam int AW    = $clog2(DEPTH)
) (
  input  logic             clk,
  input  logic             rst_n,
  input  logic [WIDTH-1:0] d,
  output logic [WIDTH-1:0] q [DEPTH],
  inout  wire              sda
);
endmodule

module type_param #(
  parameter type         T = logic [7:0],
            int unsigned N = 4
) (
  input  T in [N],
  output T out
);
endmodule

// Ports declared in the body, Verilog-1995 style.
module non_ansi (clk, d, q);
  input            clk;
  input  [7:0]     d;
  output reg [7:0] q;
endmodule

module with_defaults (
  input  logic       en = 1'b1,
  output logic [3:0] count
);
endmodule

module with_import import pkg::*; #(
  parameter W = pkg::WIDTH
) (
  input pkg::word_t a
);
endmodule
