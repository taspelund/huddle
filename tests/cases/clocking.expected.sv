interface irq_if (
  input clk
);
  clocking monitor_cb @(posedge clk);
    input         reset;
    input         irq_software, irq_timer;
    output #1step ack;
    default input #1 output #2;
  endclocking
  default clocking cb @(posedge clk);
  endclocking
endinterface
