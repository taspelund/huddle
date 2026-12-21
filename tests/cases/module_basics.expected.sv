`default_nettype none
module adder (
  input  wire [7:0] a,
  input  wire [7:0] b,
  input  wire       carry_in,
  output wire [7:0] sum,
  output wire       carry_out
);

  wire [8:0]  result;
  reg  [24:0] ticks;
  reg         on;
  half_adder ha (
    .a     (a[0]),
    .b     (b[0]),
    .sum   (sum[0]),
    .carry (result[1])
  );
  assign result = {carry_out, sum};  // concat
  assign led    = {6{~on}};          // replicate
  always @(posedge clk) begin
    if (btn1 || btn2) begin
      ticks <= 0;
      on    <= 0;
    end else if (ticks == `ONE_SEC_TICKS - 1) begin
      ticks <= 0;
      on    <= ~on;
    end else ticks <= ticks + 1;
  end

endmodule
