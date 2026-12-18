module m;
  initial begin
    if (!uvm_config_db#(virtual push_pull_if#(HostDataWidth, DeviceDataWidth))::get(
      this, "", "vif", cfg.vif
    )) x = 1;
  end
endmodule
