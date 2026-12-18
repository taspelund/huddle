module m;
  property p_handshake(req,ack, int unsigned max = 4);
    @(posedge clk)  disable iff (rst)
    req |-> ##[1:max] ack;
  endproperty : p_handshake
  sequence s_burst (logic [3:0] n, sequence s, local input int k = 0);
    start ##1 (busy [*1:$]) ##1 done;
  endsequence
  property p_local;
    logic [7:0] v;
    (valid, v = data) |=> strong(out == v);
  endproperty
  assert property (p_handshake(a, b));
  assert property (@(posedge clk) (W)'(x) == 1);
endmodule
