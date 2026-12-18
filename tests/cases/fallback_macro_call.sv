module m;
  initial begin
    `DV_CHECK(a,
       rd == 1; rs1 == 2;)
    x  =  1;
    `uvm_info(`gfn, "x", UVM_LOW)
    y  =  2;
  end
endmodule
