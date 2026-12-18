module width_lists;
  import pkg_alpha::thing_one,
      pkg_beta::thing_two, pkg_gamma::*;
  logic [7:0] valid_0, valid_1, state_2,
      state_3, addr_4;
  wire [3:0]  alpha_wire = beta_wire,
      gamma_wire = delta_wire;
  always @(posedge clock_signal
      or negedge reset_n
      or posedge other_trigger) x <= y;
  covergroup cg @(posedge clk);
    cr: cross cp_alpha, cp_beta,
        cp_gamma, cp_delta;
  endgroup
endmodule
