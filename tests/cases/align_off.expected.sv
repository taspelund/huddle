module align_off (
  input logic clk,
  input logic [31:0] wide_data,
  output logic signed [7:0] out
);
  logic a;  // first
  logic [15:0] mid;  // second
  assign a = 1'b0;
  assign mid_name = 2'b10;
  always_comb
    case (op)
      ADD: res = a + b;
      SUBTRACT: res = a - b;
    endcase
  sub u_sub (
    .clk(clk),
    .data_in(wide_data),
    .q(out)
  );
endmodule
