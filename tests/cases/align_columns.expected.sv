module align_columns (
  input  logic               clk,
  input  logic        [31:0] wide_data,
  output logic signed [7:0]  out,
  inout  wire                io
);
  logic            a;
  logic [15:0]     mid = 16'h0;
  wire  [3:0][7:0] packed_bytes;
  integer          count;

  logic separated_by_blank_line;

  assign a                   = 1'b0;
  assign mid_name            = 2'b10;
  assign longest_signal_name = 3'b111;

  always_ff @(posedge clk) begin
    q        <= d;
    longer_q <= longer_d;
    x        = 1;
  end

  always_comb
    case (op)
      ADD:      res = a + b;
      SUBTRACT: res = a - b;
      default:  res = '0;
    endcase

  sub u_sub (
    .clk     (clk),
    .data_in (wide_data),
    .q       (out)
  );
endmodule
