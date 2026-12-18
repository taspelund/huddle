module m;
  initial begin
    `DV_SPINWAIT_EXIT(a  =  1;,
       wait (done))
    x  =  1;
    `uvm_info(`gfn, "x", UVM_LOW)
    y  =  2;
  end
endmodule
