module instances;
  fifo #(
    .WIDTH (8),
    .DEPTH (16)
  ) u_fifo (
    .clk     (clk),
    .rst_n   (rst_n),
    .wr_en   (push),
    .wr_data (din),
    .rd_en   (pop),
    .rd_data (dout),
    .full    (),
    .empty   (empty)
  );
  fifo #(
    8,
    16
  ) u_positional (clk, rst_n, push, din, pop, dout);
  sync u_sync (.*);
  sync u_implicit (
    .clk,
    .d,
    .q (q_sync)
  );
  sync u_mixed (.clk, .*);
  buffer u_buf [3:0] (
    .in  (bus_in),
    .out (bus_out)
  );
  inv u_a (
    .a (x),
    .y (nx)
  ), u_b (
    .a (y),
    .y (ny)
  );
  and g_and (o, a, b);
  nand #1 g_nand (o2, a, b);
  bufif0 (weak0, strong1) g_buf (o3, a, en);
  adder #(
    .W(8)
  ) u_adder (
    .a (a),
    .b (b)
  );
endmodule
