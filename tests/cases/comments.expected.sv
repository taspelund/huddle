// file header
/* block
     header */
module m (
  input a,  // the a input
  // group comment
  input b
  // after the last port
);
  `ifdef SIM
  initial $display("sim");  // trailing
  `endif // SIM
  always_comb begin
    x = a /* inline */ + b;
    // before end
  end
  always_comb begin
    case (sel)
      2'b00,
      // odd ones
      2'b01: y = 1;
      default: y = 0;  // fallback
    endcase
  end

  assign masked =
      // only the low bits are valid here
      data & mask;

  task t;
    begin
      x = 1;
    end  /* end of block */
  endtask
endmodule
// end of file
