// With v_files = "systemverilog", .v files may use SystemVerilog.
module m (
  input  logic       clk,
  output logic [7:0] q
);
  always_ff @(posedge clk) q <= q + 1;
endmodule
