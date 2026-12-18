module m;
  always_comb
    case (s)
      A:       if (x) y = 1;
               else y = 2;
      LONGER:  if (x) begin
                 y = 3;
               end else y = 4;
      default: y = 0;
    endcase
endmodule
