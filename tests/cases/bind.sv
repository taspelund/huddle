module m;
  bind prim_alert_rxtx_tb
        prim_alert_rxtx_assert_fpv prim_alert_rxtx_assert_fpv (
    .clk_i,
    .rst_ni
  );
  bind ibex_core core_ibex_pmp_fcov_if
  #(.PMPGranularity(PMPGranularity)) u_pmp_fcov_if (.*);
  bind top.dut : u_a, u_b checker_m u_chk(.clk(clk));
endmodule
