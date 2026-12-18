class c;
  task body();
    @p_sequencer.monitor_tick;
    @(cfg.vif.cb)   x  =  1;
  endtask
endclass
