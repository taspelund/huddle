module m;
  a1: assert property (@(posedge clk) disable iff (!rst_n) req |-> ##[1:3] ack);
  cover property (@(posedge clk) a ##1 b[*2] ##1 c[->1] ##1 d[=2]);
  assume property (@(posedge clk) not (a and b) or c);
  assert property (@(posedge clk) start |=> busy throughout (##[0:$] done));
  assert property (@(posedge clk) a |-> s_eventually [1:$] b);
  `ASSERT(SelKnown_A, ##1 !$isunknown(sel_i), clk_i, 0)
  `ASSERT(Ack_A, req_i |-> ##[1:4] ack_o and !err_o, clk_i, !rst_ni)
  always @(posedge a or posedge b) x <= 1;
  assert property (
    @(posedge clk_i) disable iff (!rst_ni)
    request_valid && !request_ready
        |=> $stable(request_data) ##1 request_valid[*1:$] ##1 request_ready
  );
endmodule
