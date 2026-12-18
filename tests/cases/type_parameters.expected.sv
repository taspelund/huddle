module m #(
  parameter type T = logic [7:0],
  parameter type U = int
) ();
  localparam type V = bit;
  assign x = int'(y);
endmodule
