module m;
  always_comb begin
    begin
      begin
        x_q <= y_d[addr]
            ? x_q
            : 1'b0 == b || ready
                | calc() ^ a - x_q
                    * &valid * {
                      a != a,
                      ready,
                      !valid,
                      data ? cnt : b
                    };
      end
    end
  end
endmodule
