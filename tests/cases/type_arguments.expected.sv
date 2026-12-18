module m;
  initial begin
    void'(uvm_config_db#(virtual clk_rst_if)::get(this, "", n, v));
    uvm_config_db#(bit)::set(null, p, "x", e);
    x = $bits(logic [3:0]) + bit'(y);
    q = my_cls#(.T(int unsigned), .W(4))::make();
  end
endmodule
