module m;
  if (G) begin : g
    assign init_update_d =
        wr_en_seed ? 1'b1
        : last_init_update
            /* fz */ ? 1'b0
        : init_update_q;
  end
endmodule
