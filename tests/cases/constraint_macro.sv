class c;
  constraint clk_freqs_c {
    foreach (clk_freqs_mhz[i]) {
      `DV_COMMON_CLK_CONSTRAINT( clk_freqs_mhz[i] )
      clk_freqs_mhz[i]  >  0;
    }
  }
endclass
