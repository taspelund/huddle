package bus_pkg;
  parameter int WIDTH = 32;
  typedef logic [WIDTH-1:0]  word_t;
  typedef enum {READ, WRITE} op_t;
  function automatic word_t swap(word_t w);
    return {w[15:0], w[31:16]};
  endfunction
endpackage : bus_pkg

import bus_pkg::*;

interface bus_if #(
  parameter int W = 32
) (
  input logic clk
);
  logic         valid, ready;
  logic [W-1:0] data;
  modport master (output valid, data, input ready);
  modport slave (input valid, data, output ready);
endinterface : bus_if

module consumer (
        bus_if.slave bus,
  input logic        clk
);
  import bus_pkg::word_t;
  assign bus.ready = 1'b1;
endmodule

program automatic test (
  input logic clk
);
  initial $display("test");
endprogram
