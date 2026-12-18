module m;
  initial begin
    while (rdata_queue.try_get(
      resp
    )) /* fz */;
  end
endmodule
