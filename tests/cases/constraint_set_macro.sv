class c;
  constraint clk_freq_mhz_c {
    `DV_COMMON_CLK_CONSTRAINT(clk_freq_mhz)
    foreach (clk_freqs_mhz[i]) {
      `DV_COMMON_CLK_CONSTRAINT( clk_freqs_mhz[i] )
    }
    if (a) {b, c} == 2;
    if (a) {b, c} inside {[0:3]};
  }
endclass
