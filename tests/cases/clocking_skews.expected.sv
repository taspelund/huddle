interface i (
  input clk
);
  clocking driver_cb @(posedge clk);
    default output negedge;
    input posedge #2 a;
    output           b;
  endclocking
endinterface
