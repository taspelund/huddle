module m;
  default disable iff !rst_ni;
  default disable iff (rst || dft_mode);
  default clocking @(posedge clk_i);
  endclocking
endmodule
