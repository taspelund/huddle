module m;
  for (genvar i = 0; i
      < N; ++i) begin : g
    covergroup g;
      cp_state_when_inval_start: coverpoint fill_buffer_state
        /* fz */ iff (icache_inval_start);
    endgroup
  end
endmodule
