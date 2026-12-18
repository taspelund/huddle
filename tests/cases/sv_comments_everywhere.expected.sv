//! File doc comment.
/**
 * Doc block, with its own
 * indentation inside.
 */
module m #(
  // parameter group
  parameter W = 8 /* width */,
  parameter D = 4  // depth
) (
  input          clk,  // clock
  /* reset */ input          rst,
  output [W-1:0] q
);
  // Before a declaration.
  logic         a;    // trailing a
  logic         bb;   // trailing bb, aligned with a
  logic [W-1:0] ccc;  // and ccc

  always_ff @(posedge clk) begin  // after begin
    if (rst)                      // after condition
      q <= '0;
    // between if and else
    else q <= q + 1;  // after statement
  end                 // after end

  sub u_sub (
    .a (a),  // first
    // between connections
    .b (bb)  /* after last */
  );

  assign x  = a &  // after operator
      bb;
  assign y  = /* leading */ a;
  assign zz = a + bb + ccc + a + bb + ccc + a + bb + ccc;  // a trailing comment that pushes this line well past the width limit
endmodule  // m
/* trailing block */
