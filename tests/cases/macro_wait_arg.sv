module m;
  initial begin
    `DV_SPINWAIT_EXIT(while (cfg.vif.mon_cb.ack) @(cfg.vif.mon_cb);,
                      wait (cfg.in_reset))
    x  =  1;
  end
endmodule
